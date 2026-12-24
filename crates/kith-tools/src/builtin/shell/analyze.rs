//! Static risk analysis for shell commands using `tree-sitter-bash`.
//!
//! Splits a shell command line into individual sub-commands (across pipelines, boolean lists,
//! semicolons, subshells, command substitutions, and nested `sh -c` invocations), classifies each
//! sub-command and output redirection, and aggregates the highest risk.

use kith_protocol::permission::Risk;
use tree_sitter::{Node, Parser};

const MAX_NESTED_DEPTH: usize = 4;

/// One parsed command invocation found in a shell command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubCommand {
    /// Raw source slice of this command.
    pub raw: String,
    /// Resolved static program name when not dynamically expanded.
    pub program: Option<String>,
    /// Static argument tokens (quotes stripped when static).
    pub args: Vec<String>,
    /// True if the program name or any argument contains dynamic expansion (`$var`, `$(...)`, etc.).
    pub has_dynamic_tokens: bool,
    /// Risk estimated for this individual command (excluding separate child substitutions).
    pub risk: Risk,
}

/// One output/write file redirection found in a shell command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteRedirect {
    pub operator: String,
    pub target: String,
    pub is_dynamic: bool,
    pub risk: Risk,
}

/// Structured result of analyzing a shell command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandAnalysis {
    pub subcommands: Vec<SubCommand>,
    pub write_redirects: Vec<WriteRedirect>,
    pub parse_error: bool,
    pub risk: Risk,
}

/// Parse `command` with `tree-sitter-bash` and classify every sub-command, pipeline, and redirect.
pub fn analyze_command(command: &str) -> CommandAnalysis {
    analyze_with_depth(command, 0)
}

fn analyze_with_depth(command: &str, depth: usize) -> CommandAnalysis {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return CommandAnalysis {
            subcommands: Vec::new(),
            write_redirects: Vec::new(),
            parse_error: false,
            risk: Risk::ReadOnly,
        };
    }

    let mut parser = Parser::new();
    if parser.set_language(&tree_sitter_bash::LANGUAGE.into()).is_err() {
        return CommandAnalysis {
            subcommands: Vec::new(),
            write_redirects: Vec::new(),
            parse_error: true,
            risk: Risk::Exec,
        };
    }

    let Some(tree) = parser.parse(command, None) else {
        return CommandAnalysis {
            subcommands: Vec::new(),
            write_redirects: Vec::new(),
            parse_error: true,
            risk: Risk::Exec,
        };
    };

    let root = tree.root_node();
    let parse_error = root.has_error();
    let mut analyzer = Analyzer {
        src: command.as_bytes(),
        depth,
        subcommands: Vec::new(),
        write_redirects: Vec::new(),
        risk: if parse_error { Risk::Exec } else { Risk::ReadOnly },
    };
    analyzer.visit(root);

    // If there were no recognized commands at all and no write redirects (for example, bare
    // unknown syntax or unparseable fragments), keep a conservative floor when parse_error is set.
    if analyzer.subcommands.is_empty() && analyzer.write_redirects.is_empty() && parse_error {
        analyzer.bump_risk(Risk::Exec);
    }

    CommandAnalysis {
        subcommands: analyzer.subcommands,
        write_redirects: analyzer.write_redirects,
        parse_error,
        risk: analyzer.risk,
    }
}

struct Analyzer<'a> {
    src: &'a [u8],
    depth: usize,
    subcommands: Vec<SubCommand>,
    write_redirects: Vec<WriteRedirect>,
    risk: Risk,
}

impl<'a> Analyzer<'a> {
    fn bump_risk(&mut self, candidate: Risk) {
        if candidate > self.risk {
            self.risk = candidate;
        }
    }

    fn text(&self, node: Node<'_>) -> String {
        node.utf8_text(self.src).unwrap_or_default().to_owned()
    }

    fn visit(&mut self, node: Node<'_>) {
        match node.kind() {
            "pipeline" => {
                self.visit_pipeline(node);
                return;
            }
            "command" => {
                self.visit_command(node);
                return;
            }
            "file_redirect" => {
                self.visit_file_redirect(node);
                return;
            }
            "process_substitution" => {
                // `>(cmd)` acts like a write target; always at least LocalWrite and visit inner commands.
                if self.text(node).starts_with(">(") {
                    self.bump_risk(Risk::LocalWrite);
                }
            }
            "variable_assignment" => {
                self.check_env_assignment(node);
            }
            "ERROR" => {
                self.bump_risk(Risk::Exec);
            }
            _ => {}
        }

        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            self.visit(child);
        }
    }

    fn visit_pipeline(&mut self, node: Node<'_>) {
        let start_idx = self.subcommands.len();
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            self.visit(child);
        }

        // Detect `curl/wget ... | sh/bash/python/...` across stages of this pipeline.
        let stage_cmds = &self.subcommands[start_idx..];
        let mut saw_downloader = false;
        for cmd in stage_cmds {
            if let Some(prog) = cmd.program.as_deref() {
                let base = base_program(prog);
                if saw_downloader && is_pipe_exec_sink(base, &cmd.args) {
                    self.bump_risk(Risk::Critical);
                    break;
                }
                if is_downloader(base) {
                    saw_downloader = true;
                }
            }
        }
    }

    fn visit_command(&mut self, node: Node<'_>) {
        let mut program: Option<String> = None;
        let mut program_dynamic = false;
        let mut args: Vec<String> = Vec::new();
        let mut args_dynamic = false;
        let mut dangerous_env = false;

        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            match child.kind() {
                "variable_assignment" => {
                    if self.is_dangerous_env_assignment(child) {
                        dangerous_env = true;
                    }
                    // Visit RHS in case it contains `$(...)`.
                    self.visit_substitutions(child);
                }
                "command_name" => {
                    let (val, dyn_tok) = self.decode_token(child);
                    program = (!val.is_empty()).then_some(val);
                    program_dynamic = dyn_tok;
                    self.visit_substitutions(child);
                }
                "file_redirect" => {
                    self.visit_file_redirect(child);
                }
                "heredoc_redirect" | "herestring_redirect" => {
                    self.visit_substitutions(child);
                }
                _ if child.is_named() => {
                    let (val, dyn_tok) = self.decode_token(child);
                    args.push(val);
                    args_dynamic |= dyn_tok;
                    self.visit_substitutions(child);
                }
                _ => {}
            }
        }

        let has_dynamic_tokens = program_dynamic || args_dynamic;
        let mut cmd_risk = if dangerous_env || program_dynamic {
            Risk::Exec
        } else if let Some(ref prog) = program {
            classify_command(prog, &args, args_dynamic, self.depth)
        } else {
            Risk::Exec
        };

        // Even when a dangerous env var was set, escalate if the underlying command itself is Critical.
        if dangerous_env && let Some(ref prog) = program {
            cmd_risk = cmd_risk.max(classify_command(prog, &args, args_dynamic, self.depth));
        }

        self.bump_risk(cmd_risk);
        self.subcommands.push(SubCommand { raw: self.text(node), program, args, has_dynamic_tokens, risk: cmd_risk });
    }

    /// Recursively visit any embedded command or process substitutions in `node` (including `node` itself).
    fn visit_substitutions(&mut self, node: Node<'_>) {
        match node.kind() {
            "command_substitution" => {
                let mut inner = node.walk();
                for gc in node.children(&mut inner) {
                    self.visit(gc);
                }
                return;
            }
            "process_substitution" => {
                self.visit(node);
                return;
            }
            _ => {}
        }
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            self.visit_substitutions(child);
        }
    }

    fn visit_file_redirect(&mut self, node: Node<'_>) {
        let mut operator = String::new();
        let mut destination: Option<Node<'_>> = None;
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            if !child.is_named() {
                let tok = self.text(child);
                if matches!(tok.as_str(), ">" | ">>" | ">|" | "&>" | "&>>" | "<>" | "<" | "<&" | ">&") {
                    operator = tok;
                }
            } else if child.kind() != "file_descriptor" {
                destination = Some(child);
            }
        }

        if let Some(dest) = destination {
            self.visit_substitutions(dest);
        }

        // Input redirects (`<`, `<&`) do not write to files.
        if matches!(operator.as_str(), "" | "<" | "<&") {
            return;
        }

        let Some(dest_node) = destination else {
            self.bump_risk(Risk::Exec);
            return;
        };

        let (target, is_dynamic) = self.decode_token(dest_node);

        // `2>&1`, `>&2`, `>&-` duplicate or close file descriptors rather than writing files.
        if operator == ">&" && (target == "-" || target.chars().all(|c| c.is_ascii_digit())) {
            return;
        }

        if target == "/dev/null" && !is_dynamic {
            return;
        }

        let risk = classify_redirect_target(&target, is_dynamic);
        self.bump_risk(risk);
        self.write_redirects.push(WriteRedirect { operator, target, is_dynamic, risk });
    }

    fn check_env_assignment(&mut self, node: Node<'_>) {
        if self.is_dangerous_env_assignment(node) {
            self.bump_risk(Risk::Exec);
        }
    }

    fn is_dangerous_env_assignment(&self, node: Node<'_>) -> bool {
        let Some(name_node) = node.child_by_field_name("name") else {
            return false;
        };
        is_dangerous_env_var(&self.text(name_node))
    }

    /// Decode a bash word/string node into its static string value and whether it contains expansions.
    fn decode_token(&self, node: Node<'_>) -> (String, bool) {
        match node.kind() {
            "command_name" => {
                if let Some(child) = node.named_child(0) {
                    self.decode_token(child)
                } else {
                    (self.text(node), false)
                }
            }
            "word" | "number" => (unescape_word(&self.text(node)), false),
            "raw_string" => {
                let raw = self.text(node);
                let inner = raw.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')).unwrap_or(&raw);
                (inner.to_owned(), false)
            }
            "string" => {
                let mut out = String::new();
                let mut dynamic = false;
                let mut cursor = node.walk();
                for child in node.children(&mut cursor) {
                    match child.kind() {
                        "string_content" => out.push_str(&unescape_double_quoted(&self.text(child))),
                        "\"" => {}
                        _ => {
                            dynamic = true;
                            out.push_str(&self.text(child));
                        }
                    }
                }
                (out, dynamic)
            }
            "concatenation" => {
                let mut out = String::new();
                let mut dynamic = false;
                let mut cursor = node.walk();
                for child in node.children(&mut cursor) {
                    let (part, part_dyn) = self.decode_token(child);
                    out.push_str(&part);
                    dynamic |= part_dyn;
                }
                (out, dynamic)
            }
            "simple_expansion" | "expansion" | "command_substitution" | "process_substitution" | "ansi_c_string" => {
                (self.text(node), true)
            }
            _ => {
                let dynamic = has_dynamic_descendant(node);
                (self.text(node), dynamic)
            }
        }
    }
}

fn has_dynamic_descendant(node: Node<'_>) -> bool {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if matches!(
            child.kind(),
            "simple_expansion" | "expansion" | "command_substitution" | "process_substitution" | "ansi_c_string"
        ) || has_dynamic_descendant(child)
        {
            return true;
        }
    }
    false
}

fn unescape_word(word: &str) -> String {
    let mut out = String::with_capacity(word.len());
    let mut chars = word.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\'
            && let Some(next) = chars.next()
        {
            out.push(next);
            continue;
        }
        out.push(ch);
    }
    out
}

fn unescape_double_quoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\'
            && let Some(next) = chars.next()
        {
            if matches!(next, '"' | '\\' | '$' | '`') {
                out.push(next);
            } else {
                out.push('\\');
                out.push(next);
            }
            continue;
        }
        out.push(ch);
    }
    out
}

fn base_program(program: &str) -> &str {
    program.rsplit('/').next().unwrap_or(program)
}

fn is_standard_program_path(program: &str) -> bool {
    !program.contains('/')
        || program.starts_with("/bin/")
        || program.starts_with("/usr/bin/")
        || program.starts_with("/usr/local/bin/")
        || program.starts_with("/opt/homebrew/bin/")
}

fn is_dangerous_env_var(name: &str) -> bool {
    matches!(name, "PATH" | "BASH_ENV" | "ENV" | "IFS" | "SHELLOPTS" | "PS4" | "CDPATH")
        || name.starts_with("LD_")
        || name.starts_with("DYLD_")
}

fn is_downloader(base: &str) -> bool {
    matches!(base, "curl" | "wget" | "fetch" | "http" | "xh")
}

fn is_shell_interpreter(base: &str) -> bool {
    matches!(base, "sh" | "bash" | "zsh" | "dash" | "fish" | "ksh" | "ash" | "csh" | "tcsh" | "eval" | "source" | ".")
}

fn is_pipe_exec_sink(base: &str, args: &[String]) -> bool {
    if is_shell_interpreter(base) || matches!(base, "python" | "python3" | "perl" | "ruby" | "node" | "deno" | "bun") {
        return true;
    }
    if matches!(base, "sudo" | "env" | "command" | "nohup")
        && let Some(inner) = unwrap_leading_command(base, args)
    {
        return is_pipe_exec_sink(base_program(inner.0), inner.1);
    }
    false
}

pub(super) fn classify_redirect_target(target: &str, is_dynamic: bool) -> Risk {
    if is_dynamic {
        return Risk::Exec;
    }
    let lower = target.to_ascii_lowercase();
    if lower.starts_with("/dev/sd")
        || lower.starts_with("/dev/nvme")
        || lower.starts_with("/dev/disk")
        || lower.starts_with("/etc/")
        || lower.starts_with("/boot/")
        || lower.starts_with("/usr/")
        || lower.starts_with("/system/")
        || target.contains("/.ssh/")
        || target.starts_with("~/.ssh")
        || target.contains("/.kith/")
        || target.starts_with("~/.kith")
        || target.contains(".git/hooks")
        || target.ends_with(".git/config")
        || matches!(
            target.rsplit('/').next(),
            Some(".bashrc" | ".bash_profile" | ".zshrc" | ".zprofile" | ".profile" | "authorized_keys")
        )
    {
        return Risk::Critical;
    }
    Risk::LocalWrite
}

pub(super) fn classify_command(program: &str, args: &[String], args_dynamic: bool, depth: usize) -> Risk {
    let base = base_program(program);

    // 1. Always-critical commands (privilege escalation, filesystem destruction, raw block IO).
    if matches!(
        base,
        "sudo"
            | "su"
            | "doas"
            | "pkexec"
            | "mkfs"
            | "fdisk"
            | "parted"
            | "diskutil"
            | "mount"
            | "umount"
            | "dd"
            | "shutdown"
            | "reboot"
            | "poweroff"
            | "halt"
            | "wipefs"
            | "shred"
    ) || base.starts_with("mkfs.")
    {
        return Risk::Critical;
    }

    // 2. Transparent wrappers (`env`, `command`, `time`, `nohup`, `nice`, `timeout`, `xargs`).
    if matches!(base, "env" | "command" | "time" | "nohup" | "nice" | "timeout") {
        if base == "env" && args.is_empty() {
            return if is_standard_program_path(program) { Risk::ReadOnly } else { Risk::Exec };
        }
        if base == "env" && args.iter().any(|a| a.split_once('=').is_some_and(|(k, _)| is_dangerous_env_var(k))) {
            let inner_risk = unwrap_leading_command(base, args)
                .map(|(p, rest)| classify_command(p, rest, args_dynamic, depth))
                .unwrap_or(Risk::Exec);
            return inner_risk.max(Risk::Exec);
        }
        if let Some((inner_prog, inner_args)) = unwrap_leading_command(base, args) {
            return classify_command(inner_prog, inner_args, args_dynamic, depth);
        }
        return Risk::Exec;
    }

    if base == "xargs" {
        if let Some((inner_prog, inner_args)) = unwrap_xargs_command(args) {
            return classify_command(inner_prog, inner_args, args_dynamic, depth).max(Risk::LocalWrite);
        }
        return Risk::Exec;
    }

    // 3. Nested shell invocations (`sh -c "..."`, `bash -lc "..."`, `eval "..."`).
    if is_shell_interpreter(base) {
        if depth < MAX_NESTED_DEPTH
            && !args_dynamic
            && let Some(script) = extract_shell_inline_script(base, args)
        {
            return analyze_with_depth(script, depth + 1).risk.max(Risk::Exec);
        }
        return Risk::Exec;
    }

    // 4. Context-sensitive commands with Critical / LocalWrite / ReadOnly branches.
    match base {
        "rm" => return classify_rm(args),
        "chmod" | "chown" => {
            if has_flag(args, &["-R", "--recursive"]) {
                return Risk::Critical;
            }
            return Risk::Exec;
        }
        "git" => return classify_git(program, args, args_dynamic),
        "find" => return classify_find(program, args, args_dynamic, depth),
        "sed" => {
            if has_flag(args, &["-i", "--in-place"]) || args.iter().any(|a| a.starts_with("-i")) {
                return Risk::LocalWrite;
            }
            return if is_standard_program_path(program) { Risk::ReadOnly } else { Risk::Exec };
        }
        "sort" => {
            if has_flag(args, &["-o", "--output"]) || args.iter().any(|a| a.starts_with("--output=")) {
                return Risk::LocalWrite;
            }
            return if is_standard_program_path(program) { Risk::ReadOnly } else { Risk::Exec };
        }
        "yq" => {
            if has_flag(args, &["-i", "--inplace"]) {
                return Risk::LocalWrite;
            }
            return if is_standard_program_path(program) { Risk::ReadOnly } else { Risk::Exec };
        }
        _ => {}
    }

    // Custom relative/non-standard paths (e.g. `./ls`) are never treated as safe built-ins.
    if !is_standard_program_path(program) {
        return Risk::Exec;
    }

    // 5. Reversible local-write utilities (docs §7.1).
    if matches!(base, "mkdir" | "touch" | "cp" | "mv" | "ln" | "tee") {
        return Risk::LocalWrite;
    }

    // 6. Strict read-only allow-list.
    if is_readonly_builtin(base) {
        return Risk::ReadOnly;
    }

    Risk::Exec
}

fn classify_rm(args: &[String]) -> Risk {
    let mut recursive = false;
    let mut past_options = false;
    for arg in args {
        if !past_options && arg == "--" {
            past_options = true;
            continue;
        }
        if !past_options && arg.starts_with("--") {
            if arg == "--recursive" {
                recursive = true;
            }
            continue;
        }
        if !past_options && arg.starts_with('-') && arg.len() > 1 {
            if arg[1..].chars().any(|c| c == 'r' || c == 'R') {
                recursive = true;
            }
            continue;
        }
        if matches!(arg.as_str(), "/" | "/*" | "~" | "~/" | "$HOME" | "$HOME/") {
            return Risk::Critical;
        }
    }
    if recursive { Risk::Critical } else { Risk::Exec }
}

fn classify_git(program: &str, args: &[String], args_dynamic: bool) -> Risk {
    if !is_standard_program_path(program) {
        return Risk::Exec;
    }
    // Skip global git flags (`-C <dir>`, `--no-pager`, `-c k=v`, `--git-dir=...`, etc.).
    let mut idx = 0;
    while idx < args.len() {
        let arg = args[idx].as_str();
        if matches!(arg, "-C" | "-c" | "--git-dir" | "--work-tree" | "--namespace" | "--super-prefix") {
            idx += 2;
        } else if arg.starts_with('-') {
            idx += 1;
        } else {
            break;
        }
    }
    let Some(sub) = args.get(idx).map(String::as_str) else {
        return if args_dynamic { Risk::Exec } else { Risk::ReadOnly };
    };
    let rest = &args[idx + 1..];

    match sub {
        "push" | "filter-branch" | "filter-repo" => Risk::Critical,
        "reset" => {
            if has_flag(rest, &["--hard"]) {
                Risk::Critical
            } else {
                Risk::LocalWrite
            }
        }
        "clean" => {
            if has_short_or_long_flag(rest, 'f', "--force") {
                Risk::Critical
            } else {
                Risk::LocalWrite
            }
        }
        "branch" => {
            if has_short_or_long_flag(rest, 'D', "") {
                Risk::Critical
            } else if !args_dynamic && is_readonly_git_branch(rest) {
                Risk::ReadOnly
            } else {
                Risk::LocalWrite
            }
        }
        "tag" => {
            if !args_dynamic && is_readonly_git_tag(rest) {
                Risk::ReadOnly
            } else {
                Risk::LocalWrite
            }
        }
        "remote" => {
            if !args_dynamic && is_readonly_git_remote(rest) {
                Risk::ReadOnly
            } else {
                Risk::LocalWrite
            }
        }
        "config" => {
            if !args_dynamic && has_flag(rest, &["--get", "--get-all", "--list", "-l", "--show-origin"]) {
                Risk::ReadOnly
            } else {
                Risk::LocalWrite
            }
        }
        "stash" => match rest.first().map(String::as_str) {
            Some("list" | "show") if !args_dynamic => Risk::ReadOnly,
            Some("clear") => Risk::Critical,
            _ => Risk::LocalWrite,
        },
        "reflog" => match rest.first().map(String::as_str) {
            Some("expire" | "delete") => Risk::Critical,
            _ if !args_dynamic => Risk::ReadOnly,
            _ => Risk::Exec,
        },
        "status" | "diff" | "log" | "show" | "blame" | "annotate" | "rev-parse" | "rev-list" | "ls-files"
        | "ls-tree" | "describe" | "shortlog" | "grep" | "cat-file" | "merge-base" | "name-rev" | "check-ignore"
        | "for-each-ref" | "version" | "help" => Risk::ReadOnly,
        "add" | "commit" | "checkout" | "switch" | "restore" | "merge" | "cherry-pick" | "mv" | "rm" | "revert" => {
            Risk::LocalWrite
        }
        _ => Risk::Exec,
    }
}

fn is_readonly_git_branch(rest: &[String]) -> bool {
    if rest.is_empty() {
        return true;
    }
    let has_mutating = rest.iter().any(|a| {
        matches!(a.as_str(), "-d" | "-D" | "-m" | "-M" | "-c" | "-C" | "--delete" | "--move" | "--copy")
            || a.starts_with("--set-upstream")
            || a.starts_with("--unset-upstream")
    });
    if has_mutating {
        return false;
    }
    let has_list_flag = rest.iter().any(|a| {
        matches!(a.as_str(), "-a" | "--all" | "-r" | "--remotes" | "-l" | "--list" | "--show-current" | "-v" | "-vv")
    });
    let positional = rest.iter().any(|a| !a.starts_with('-'));
    has_list_flag || !positional
}

fn is_readonly_git_tag(rest: &[String]) -> bool {
    rest.is_empty() || rest.iter().any(|a| matches!(a.as_str(), "-l" | "--list"))
}

fn is_readonly_git_remote(rest: &[String]) -> bool {
    matches!(rest.first().map(String::as_str), None | Some("-v" | "--verbose" | "show" | "get-url"))
}

fn classify_find(program: &str, args: &[String], args_dynamic: bool, depth: usize) -> Risk {
    let mut risk = if is_standard_program_path(program) { Risk::ReadOnly } else { Risk::Exec };
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-delete" => risk = risk.max(Risk::Critical),
            "-fls" | "-fprint" | "-fprint0" | "-fprintf" => risk = risk.max(Risk::LocalWrite),
            "-exec" | "-execdir" | "-ok" | "-okdir" => {
                let start = i + 1;
                let mut end = start;
                while end < args.len() && args[end] != ";" && args[end] != "+" {
                    end += 1;
                }
                let exec_risk = if let Some((prog, rest)) = args[start..end].split_first() {
                    classify_command(prog, rest, args_dynamic, depth).max(Risk::Exec)
                } else {
                    Risk::Exec
                };
                risk = risk.max(exec_risk);
                i = end;
            }
            _ => {}
        }
        i += 1;
    }
    risk
}

fn is_readonly_builtin(base: &str) -> bool {
    matches!(
        base,
        "ls" | "ll"
            | "la"
            | "dir"
            | "tree"
            | "pwd"
            | "cat"
            | "head"
            | "tail"
            | "less"
            | "more"
            | "wc"
            | "nl"
            | "tac"
            | "rev"
            | "cut"
            | "tr"
            | "uniq"
            | "paste"
            | "comm"
            | "diff"
            | "cmp"
            | "grep"
            | "egrep"
            | "fgrep"
            | "rg"
            | "ag"
            | "fd"
            | "which"
            | "whereis"
            | "type"
            | "file"
            | "stat"
            | "readlink"
            | "realpath"
            | "dirname"
            | "basename"
            | "du"
            | "df"
            | "echo"
            | "printf"
            | "true"
            | "false"
            | "test"
            | "["
            | "[["
            | "seq"
            | "yes"
            | "expr"
            | "date"
            | "uname"
            | "whoami"
            | "id"
            | "hostname"
            | "uptime"
            | "ps"
            | "printenv"
            | "jq"
            | "md5"
            | "md5sum"
            | "sha256sum"
            | "shasum"
            | "cksum"
            | "strings"
            | "hexdump"
            | "xxd"
            | "od"
    )
}

fn unwrap_leading_command<'a>(wrapper: &str, args: &'a [String]) -> Option<(&'a str, &'a [String])> {
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if wrapper == "env" && arg.contains('=') && !arg.starts_with('-') {
            i += 1;
            continue;
        }
        if wrapper == "timeout" && !arg.starts_with('-') && i == 0 {
            // Skip duration positional argument.
            i += 1;
            continue;
        }
        if arg == "--" {
            i += 1;
            break;
        }
        if arg.starts_with('-') {
            if matches!(arg, "-u" | "-C" | "-n" | "-s" | "-k") {
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        break;
    }
    args.get(i).map(|prog| (prog.as_str(), &args[i + 1..]))
}

fn unwrap_xargs_command(args: &[String]) -> Option<(&str, &[String])> {
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--" {
            i += 1;
            break;
        }
        if matches!(arg, "-I" | "-n" | "-P" | "-L" | "-d" | "-E" | "-J" | "-s") {
            i += 2;
            continue;
        }
        if arg.starts_with('-') {
            i += 1;
            continue;
        }
        break;
    }
    args.get(i).map(|prog| (prog.as_str(), &args[i + 1..]))
}

fn extract_shell_inline_script<'a>(base: &str, args: &'a [String]) -> Option<&'a str> {
    if base == "eval" {
        return args.first().map(String::as_str);
    }
    for (idx, arg) in args.iter().enumerate() {
        if arg == "-c" || (arg.starts_with('-') && !arg.starts_with("--") && arg[1..].contains('c')) {
            return args.get(idx + 1).map(String::as_str);
        }
    }
    None
}

fn has_flag(args: &[String], flags: &[&str]) -> bool {
    for arg in args {
        if arg == "--" {
            break;
        }
        if flags.iter().any(|f| arg == f) {
            return true;
        }
    }
    false
}

fn has_short_or_long_flag(args: &[String], short: char, long: &str) -> bool {
    for arg in args {
        if arg == "--" {
            break;
        }
        if !long.is_empty() && arg == long {
            return true;
        }
        if arg.starts_with('-') && !arg.starts_with("--") && arg[1..].contains(short) {
            return true;
        }
    }
    false
}
