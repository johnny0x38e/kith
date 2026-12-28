//! Discovery, precedence merging, and execution support for skills, custom subagents, and custom
//! slash commands (K-141).
//!
//! Search roots (lowest -> highest precedence; later entries override earlier ones on name
//! collision):
//! - Skills: `<user_home>/.claude/skills` < `<user_home>/.agents/skills` < `<KITH_HOME>/skills` < `<project>/.claude/skills` < `<project>/.agents/skills` < `<project>/.kith/skills`
//! - Agents: `<KITH_HOME>/agents` < `<project>/.claude/agents` < `<project>/.kith/agents`
//! - Commands: `<KITH_HOME>/commands` < `<project>/.claude/commands` < `<project>/.kith/commands`

use crate::subagent::SubagentSpec;
use async_trait::async_trait;
use kith_protocol::extensions::{
    CustomAgentSummary, ExtensionScope, SessionExtensions, SkillSummary, SlashCommandSummary,
};
use kith_protocol::permission::{PermissionMode, Risk};
use kith_tools::{ActionAssessment, Tool, ToolContext, ToolError, ToolOutput, ToolSpec};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

/// Built-in read-only tool name used by the model to load a skill's full Markdown instructions on
/// demand.
pub const SKILL_TOOL: &str = "skill";

/// Maximum UTF-8 byte size returned when loading a skill's body on demand.
pub const MAX_SKILL_BODY_BYTES: usize = 64 * 1024;

/// Discovered skill metadata (the full body is read lazily from `path` on demand).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredSkill {
    pub name: String,
    pub description: String,
    pub scope: ExtensionScope,
    pub source: String,
    pub path: PathBuf,
    pub base_dir: PathBuf,
}

impl DiscoveredSkill {
    pub fn summary(&self) -> SkillSummary {
        SkillSummary {
            name: self.name.clone(),
            description: self.description.clone(),
            scope: self.scope,
            source: self.source.clone(),
        }
    }
}

/// Discovered custom subagent loaded from `agents/*.md`.
#[derive(Debug, Clone)]
pub struct DiscoveredAgent {
    pub spec: SubagentSpec,
    pub description: String,
    pub scope: ExtensionScope,
    pub source: String,
    pub path: PathBuf,
}

impl DiscoveredAgent {
    pub fn summary(&self) -> CustomAgentSummary {
        CustomAgentSummary {
            name: self.spec.name.clone(),
            description: self.description.clone(),
            scope: self.scope,
            mode: self.spec.mode,
            tools: self.spec.tools.clone(),
            model: self.spec.model.clone(),
            source: self.source.clone(),
        }
    }
}

/// Discovered custom slash command loaded from `commands/*.md`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredCommand {
    pub name: String,
    pub description: String,
    pub template: String,
    pub accepts_arguments: bool,
    pub scope: ExtensionScope,
    pub source: String,
    pub path: PathBuf,
}

impl DiscoveredCommand {
    pub fn summary(&self) -> SlashCommandSummary {
        SlashCommandSummary {
            name: self.name.clone(),
            description: self.description.clone(),
            scope: self.scope,
            accepts_arguments: self.accepts_arguments,
            source: self.source.clone(),
        }
    }
}

/// Result of expanding a user slash command invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpandedSlashCommand {
    pub name: String,
    pub prompt: String,
}

/// All skills, custom subagents, and slash commands visible to a session after precedence merging.
#[derive(Debug, Clone, Default)]
pub struct ExtensionRegistry {
    skills: BTreeMap<String, DiscoveredSkill>,
    agents: BTreeMap<String, DiscoveredAgent>,
    commands: BTreeMap<String, DiscoveredCommand>,
}

impl ExtensionRegistry {
    /// Discover and merge extensions from `kith_home` (global), the user-level compat dirs under
    /// `user_home`, and `project_root` (project).
    pub fn discover(kith_home: Option<&Path>, user_home: Option<&Path>, project_root: Option<&Path>) -> Self {
        Self::discover_with_plugin_skills(kith_home, user_home, project_root, &[])
    }

    /// Discover regular extensions and the skills directories contributed by active plugins.
    pub fn discover_with_plugin_skills(
        kith_home: Option<&Path>,
        user_home: Option<&Path>,
        project_root: Option<&Path>,
        plugin_skills: &[(PathBuf, String)],
    ) -> Self {
        let mut reg = Self::default();

        // 1. Skills: ~/.claude/skills < ~/.agents/skills < KITH_HOME < .claude/skills < .agents/skills < .kith/skills
        let mut skill_roots: Vec<(PathBuf, ExtensionScope, &'static str)> = Vec::new();
        if let Some(home) = user_home {
            skill_roots.push((home.join(".claude").join("skills"), ExtensionScope::Global, "~/.claude/skills"));
            skill_roots.push((home.join(".agents").join("skills"), ExtensionScope::Global, "~/.agents/skills"));
        }
        if let Some(home) = kith_home {
            skill_roots.push((home.join("skills"), ExtensionScope::Global, "global"));
        }
        if let Some(root) = project_root {
            skill_roots.push((root.join(".claude").join("skills"), ExtensionScope::Project, ".claude/skills"));
            skill_roots.push((root.join(".agents").join("skills"), ExtensionScope::Project, ".agents/skills"));
            skill_roots.push((root.join(".kith").join("skills"), ExtensionScope::Project, ".kith/skills"));
        }
        for (dir, scope, source) in skill_roots {
            load_skills_dir(&dir, scope, source, &mut reg.skills);
        }
        for (dir, source) in plugin_skills {
            load_skills_dir(dir, ExtensionScope::Global, source, &mut reg.skills);
        }

        // 2. Agents: KITH_HOME < .claude/agents < .kith/agents
        let mut agent_roots: Vec<(PathBuf, ExtensionScope, &'static str)> = Vec::new();
        if let Some(home) = kith_home {
            agent_roots.push((home.join("agents"), ExtensionScope::Global, "global"));
        }
        if let Some(root) = project_root {
            agent_roots.push((root.join(".claude").join("agents"), ExtensionScope::Project, ".claude/agents"));
            agent_roots.push((root.join(".kith").join("agents"), ExtensionScope::Project, ".kith/agents"));
        }
        for (dir, scope, source) in agent_roots {
            load_agents_dir(&dir, scope, source, &mut reg.agents);
        }

        // 3. Slash commands: KITH_HOME < .claude/commands < .kith/commands
        let mut command_roots: Vec<(PathBuf, ExtensionScope, &'static str)> = Vec::new();
        if let Some(home) = kith_home {
            command_roots.push((home.join("commands"), ExtensionScope::Global, "global"));
        }
        if let Some(root) = project_root {
            command_roots.push((root.join(".claude").join("commands"), ExtensionScope::Project, ".claude/commands"));
            command_roots.push((root.join(".kith").join("commands"), ExtensionScope::Project, ".kith/commands"));
        }
        for (dir, scope, source) in command_roots {
            load_commands_dir(&dir, &dir, scope, source, &mut reg.commands);
        }

        reg
    }

    pub fn skills(&self) -> impl Iterator<Item = &DiscoveredSkill> {
        self.skills.values()
    }

    pub fn retain_skills(&mut self, keep: impl Fn(&str) -> bool) {
        self.skills.retain(|name, _| keep(name));
    }

    pub fn has_skills(&self) -> bool {
        !self.skills.is_empty()
    }

    pub fn skill(&self, name: &str) -> Option<&DiscoveredSkill> {
        self.skills.get(&name.trim().to_ascii_lowercase())
    }

    pub fn agents(&self) -> impl Iterator<Item = &DiscoveredAgent> {
        self.agents.values()
    }

    pub fn subagent_specs(&self) -> Vec<SubagentSpec> {
        self.agents.values().map(|a| a.spec.clone()).collect()
    }

    pub fn custom_agent_descriptions(&self) -> Vec<(String, String)> {
        self.agents.values().map(|a| (a.spec.name.clone(), a.description.clone())).collect()
    }

    pub fn commands(&self) -> impl Iterator<Item = &DiscoveredCommand> {
        self.commands.values()
    }

    pub fn summary(&self) -> SessionExtensions {
        SessionExtensions {
            skills: self.skills.values().map(DiscoveredSkill::summary).collect(),
            agents: self.agents.values().map(DiscoveredAgent::summary).collect(),
            commands: self.commands.values().map(DiscoveredCommand::summary).collect(),
        }
    }

    /// Render the compact `# Available Skills` index injected into the system prompt.
    /// Full skill bodies are never included here; the model calls the `skill` tool on demand.
    ///
    /// The preamble explicitly directs the model to inspect this list before acting and load any
    /// matching skill via the `skill` tool first; softer phrasing ("when a task matches...") is
    /// routinely ignored by models in practice.
    pub fn render_skills_block(&self) -> String {
        if self.skills.is_empty() {
            return String::new();
        }
        let mut out = String::from(
            "# Available Skills\nBefore starting a task, check the skills below. If any skill applies to the user's request, you MUST call the `skill` tool with its exact name first to load and follow its full instructions before acting—do not guess or skip it.\n",
        );
        for skill in self.skills.values() {
            out.push_str("\n- **");
            out.push_str(&skill.name);
            out.push_str("**: ");
            if skill.description.is_empty() {
                out.push_str("(no description)");
            } else {
                out.push_str(&skill.description);
            }
        }
        out
    }

    /// Read a skill's full Markdown body on demand from disk.
    pub fn load_skill_body(&self, name: &str) -> Result<(DiscoveredSkill, String, bool), String> {
        let Some(skill) = self.skill(name) else {
            let names: Vec<&str> = self.skills.values().map(|s| s.name.as_str()).collect();
            return Err(if names.is_empty() {
                format!("unknown skill `{name}` (no skills are available)")
            } else {
                format!("unknown skill `{name}`; available skills: {}", names.join(", "))
            });
        };
        let raw = std::fs::read_to_string(&skill.path)
            .map_err(|err| format!("failed to read skill `{}` ({}): {err}", skill.name, skill.path.display()))?;
        let (_, body) = parse_frontmatter(&raw);
        let (body, truncated) = truncate_utf8_bytes(body.trim(), MAX_SKILL_BODY_BYTES);
        Ok((skill.clone(), body, truncated))
    }

    /// Expand a `/<command> [args]` message if `<command>` matches a discovered slash command or
    /// an enabled skill. Custom `commands/*.md` take precedence over same-named skills.
    pub fn expand_slash_command(&self, text: &str) -> Option<ExpandedSlashCommand> {
        let trimmed = text.trim();
        let rest = trimmed.strip_prefix('/')?;
        if rest.is_empty() {
            return None;
        }
        let (raw_cmd, raw_args) = match rest.find(char::is_whitespace) {
            Some(idx) => (&rest[..idx], rest[idx..].trim()),
            None => (rest, ""),
        };
        let key = raw_cmd.to_ascii_lowercase();
        if let Some(cmd) = self.commands.get(&key) {
            let prompt = if cmd.template.contains("$ARGUMENTS") {
                cmd.template.replace("$ARGUMENTS", raw_args)
            } else if !raw_args.is_empty() {
                format!("{}\n\n{raw_args}", cmd.template.trim_end())
            } else {
                cmd.template.clone()
            };
            return Some(ExpandedSlashCommand { name: cmd.name.clone(), prompt });
        }
        let skill = self.skills.get(&key)?;
        let prompt = if raw_args.is_empty() {
            format!("Use the `skill` tool to load and follow the `{}` skill.", skill.name)
        } else {
            format!(
                "Use the `skill` tool to load and follow the `{}` skill for the following request:\n\n{raw_args}",
                skill.name
            )
        };
        Some(ExpandedSlashCommand { name: skill.name.clone(), prompt })
    }
}

/// Built-in R0 read-only tool allowing the model to load a discovered skill's full instructions on
/// demand without triggering out-of-project path approval.
pub struct SkillTool {
    registry: Arc<RwLock<ExtensionRegistry>>,
}

impl SkillTool {
    pub fn new(registry: Arc<RwLock<ExtensionRegistry>>) -> Self {
        Self { registry }
    }

    pub fn tool_spec() -> ToolSpec {
        ToolSpec {
            name: SKILL_TOOL.into(),
            description: "Load the full Markdown instructions for a skill listed under Available Skills.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "name": {
                        "type": "string",
                        "description": "Exact skill name from Available Skills"
                    }
                },
                "required": ["name"]
            }),
            read_only: true,
        }
    }
}

#[async_trait]
impl Tool for SkillTool {
    fn spec(&self) -> ToolSpec {
        Self::tool_spec()
    }

    fn assess(&self, input: &Value, _ctx: &ToolContext) -> Result<ActionAssessment, ToolError> {
        let name = input
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ToolError::InvalidInput("missing string field `name`".into()))?;
        Ok(ActionAssessment {
            action: "skill.load".into(),
            resource: name.to_owned(),
            risk: Risk::ReadOnly,
            summary: format!("Load skill `{name}`"),
        })
    }

    async fn call(&self, input: Value, _ctx: &ToolContext) -> Result<ToolOutput, ToolError> {
        let name = input
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ToolError::InvalidInput("missing string field `name`".into()))?;
        let guard = self.registry.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        match guard.load_skill_body(name) {
            Ok((skill, body, truncated)) => {
                let mut content =
                    format!("# Skill: {}\nBase directory: {}\n\n{body}", skill.name, skill.base_dir.display());
                if truncated {
                    content.push_str("\n\n[skill content truncated]");
                }
                Ok(ToolOutput::ok(content))
            }
            Err(err) => Ok(ToolOutput::err(err)),
        }
    }
}

#[derive(Debug, Default)]
struct Frontmatter {
    scalars: HashMap<String, String>,
    lists: HashMap<String, Vec<String>>,
}

impl Frontmatter {
    fn get(&self, key: &str) -> Option<&str> {
        self.scalars.get(key).map(String::as_str).map(str::trim).filter(|s| !s.is_empty())
    }

    fn get_list(&self, key: &str) -> Option<Vec<String>> {
        if let Some(list) = self.lists.get(key)
            && !list.is_empty()
        {
            return Some(list.clone());
        }
        let raw = self.get(key)?;
        let inner = raw.strip_prefix('[').and_then(|s| s.strip_suffix(']')).unwrap_or(raw);
        let items: Vec<String> =
            inner.split(',').map(|item| unquote(item.trim())).filter(|item| !item.is_empty()).collect();
        (!items.is_empty()).then_some(items)
    }
}

/// Parse an optional leading YAML-subset frontmatter block delimited by `---` lines.
fn parse_frontmatter(raw: &str) -> (Frontmatter, &str) {
    let text = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let Some(after_open) = text.strip_prefix("---\n").or_else(|| text.strip_prefix("---\r\n")) else {
        return (Frontmatter::default(), text);
    };

    let mut fm_end = None;
    let mut body_start = 0usize;
    let mut offset = 0usize;
    for line in after_open.split_inclusive('\n') {
        let trimmed = line.trim_end_matches(['\r', '\n']).trim();
        if trimmed == "---" || trimmed == "..." {
            fm_end = Some(offset);
            body_start = offset + line.len();
            break;
        }
        offset += line.len();
    }
    // Handle closing `---` at EOF with no trailing newline.
    if fm_end.is_none() {
        let rem = &after_open[offset..];
        if matches!(rem.trim(), "---" | "...") {
            fm_end = Some(offset);
            body_start = after_open.len();
        }
    }

    let Some(end) = fm_end else {
        return (Frontmatter::default(), text);
    };
    let fm_text = &after_open[..end];
    let body = &after_open[body_start..];
    (parse_frontmatter_lines(fm_text), body)
}

fn parse_frontmatter_lines(fm_text: &str) -> Frontmatter {
    let mut fm = Frontmatter::default();
    let lines: Vec<&str> = fm_text.lines().collect();
    let mut i = 0usize;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || line.starts_with([' ', '\t']) {
            i += 1;
            continue;
        }
        let Some((raw_key, raw_val)) = line.split_once(':') else {
            i += 1;
            continue;
        };
        let key = raw_key.trim().to_ascii_lowercase();
        let val = raw_val.trim();

        if val.is_empty() {
            // Collect indented `- item` list lines or indented continuation lines.
            let mut list_items = Vec::new();
            let mut cont_lines = Vec::new();
            i += 1;
            while i < lines.len() {
                let next = lines[i];
                if next.trim().is_empty() {
                    i += 1;
                    continue;
                }
                if !next.starts_with([' ', '\t']) {
                    break;
                }
                let next_trimmed = next.trim();
                if let Some(item) = next_trimmed.strip_prefix("- ") {
                    let clean = unquote(item.trim());
                    if !clean.is_empty() {
                        list_items.push(clean);
                    }
                } else {
                    cont_lines.push(next_trimmed.to_owned());
                }
                i += 1;
            }
            if !list_items.is_empty() {
                fm.lists.insert(key, list_items);
            } else if !cont_lines.is_empty() {
                fm.scalars.insert(key, cont_lines.join(" "));
            }
        } else if matches!(val, ">" | ">-" | "|" | "|-") {
            let joiner = if val.starts_with('|') { "\n" } else { " " };
            let mut block = Vec::new();
            i += 1;
            while i < lines.len() {
                let next = lines[i];
                if next.trim().is_empty() {
                    if !block.is_empty() {
                        block.push(String::new());
                    }
                    i += 1;
                    continue;
                }
                if !next.starts_with([' ', '\t']) {
                    break;
                }
                block.push(next.trim().to_owned());
                i += 1;
            }
            fm.scalars.insert(key, block.join(joiner).trim().to_owned());
        } else {
            fm.scalars.insert(key, unquote(val));
            i += 1;
        }
    }
    fm
}

fn unquote(raw: &str) -> String {
    if raw.len() >= 2
        && ((raw.starts_with('"') && raw.ends_with('"')) || (raw.starts_with('\'') && raw.ends_with('\'')))
    {
        raw[1..raw.len() - 1].to_owned()
    } else {
        raw.to_owned()
    }
}

fn first_line_preview(body: &str) -> String {
    body.lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'))
        .or_else(|| body.lines().map(str::trim).find(|line| !line.is_empty()))
        .unwrap_or("")
        .trim_start_matches('#')
        .trim()
        .chars()
        .take(120)
        .collect()
}

fn parse_permission_mode(raw: &str) -> Option<PermissionMode> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "ask" | "manual" | "request-approval" | "request_approval" => Some(PermissionMode::Ask),
        "auto" => Some(PermissionMode::Auto),
        "beast" => Some(PermissionMode::Beast),
        _ => None,
    }
}

fn sorted_dir_entries(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    paths.sort();
    paths
}

fn is_markdown_file(path: &Path) -> bool {
    path.is_file()
        && path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("md"))
        && !path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case("README.md"))
}

fn load_skills_dir(dir: &Path, scope: ExtensionScope, source: &str, out: &mut BTreeMap<String, DiscoveredSkill>) {
    if !dir.is_dir() {
        return;
    }
    let entries = sorted_dir_entries(dir);

    // Load single-file skills first so `<dir>/SKILL.md` wins over `<name>.md` inside the same root.
    for path in &entries {
        if !is_markdown_file(path) {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if let Some(skill) = parse_skill_file(path, dir, stem, scope, source) {
            out.insert(skill.name.to_ascii_lowercase(), skill);
        }
    }

    for path in &entries {
        if !path.is_dir() {
            continue;
        }
        let Some(dir_name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if dir_name.starts_with('.') {
            continue;
        }
        let skill_md = path.join("SKILL.md");
        if !skill_md.is_file() {
            continue;
        }
        if let Some(skill) = parse_skill_file(&skill_md, path, dir_name, scope, source) {
            out.insert(skill.name.to_ascii_lowercase(), skill);
        }
    }
}

fn parse_skill_file(
    path: &Path,
    base_dir: &Path,
    default_name: &str,
    scope: ExtensionScope,
    source: &str,
) -> Option<DiscoveredSkill> {
    let raw = std::fs::read_to_string(path).ok()?;
    let (fm, body) = parse_frontmatter(&raw);
    let name = fm.get("name").unwrap_or(default_name).trim().to_owned();
    if name.is_empty() {
        return None;
    }
    let description = fm.get("description").map(str::to_owned).unwrap_or_else(|| first_line_preview(body));
    Some(DiscoveredSkill {
        name,
        description,
        scope,
        source: source.to_owned(),
        path: path.to_path_buf(),
        base_dir: base_dir.to_path_buf(),
    })
}

fn load_agents_dir(dir: &Path, scope: ExtensionScope, source: &str, out: &mut BTreeMap<String, DiscoveredAgent>) {
    if !dir.is_dir() {
        return;
    }
    for path in sorted_dir_entries(dir) {
        if !is_markdown_file(&path) {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let (fm, body) = parse_frontmatter(&raw);
        let name = fm.get("name").unwrap_or(stem).trim().to_owned();
        if name.is_empty() {
            continue;
        }
        let description = fm.get("description").map(str::to_owned).unwrap_or_else(|| first_line_preview(body));
        let trimmed_body = body.trim();
        let system_prompt = if trimmed_body.is_empty() { description.clone() } else { trimmed_body.to_owned() };
        let tools = fm.get_list("tools").or_else(|| fm.get_list("allowed-tools"));
        let mode = fm.get("mode").and_then(parse_permission_mode);
        let max_steps = fm.get("max_steps").and_then(|v| v.parse::<u32>().ok()).map(|n| n.max(1)).unwrap_or(30);
        let model = fm.get("model").map(str::to_owned);

        let spec = SubagentSpec {
            name: name.clone(),
            system_prompt,
            tools,
            mode,
            max_steps,
            max_tokens: None,
            max_wall_time: None,
            model,
        };
        out.insert(
            name.to_ascii_lowercase(),
            DiscoveredAgent { spec, description, scope, source: source.to_owned(), path },
        );
    }
}

fn load_commands_dir(
    root: &Path,
    current: &Path,
    scope: ExtensionScope,
    source: &str,
    out: &mut BTreeMap<String, DiscoveredCommand>,
) {
    if !current.is_dir() {
        return;
    }
    for path in sorted_dir_entries(current) {
        if path.is_dir() {
            if path.file_name().and_then(|n| n.to_str()).is_some_and(|n| !n.starts_with('.')) {
                load_commands_dir(root, &path, scope, source, out);
            }
            continue;
        }
        if !is_markdown_file(&path) {
            continue;
        }
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        let default_name = command_name_from_rel_path(rel);
        if default_name.is_empty() {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let (fm, body) = parse_frontmatter(&raw);
        let template = body.trim().to_owned();
        if template.is_empty() {
            continue;
        }
        let raw_name = fm.get("name").unwrap_or(&default_name).trim();
        let name = raw_name.strip_prefix('/').unwrap_or(raw_name).to_owned();
        if name.is_empty() {
            continue;
        }
        let description = fm.get("description").map(str::to_owned).unwrap_or_else(|| first_line_preview(&template));
        let accepts_arguments = template.contains("$ARGUMENTS");
        out.insert(
            name.to_ascii_lowercase(),
            DiscoveredCommand {
                name,
                description,
                template,
                accepts_arguments,
                scope,
                source: source.to_owned(),
                path,
            },
        );
    }
}

fn command_name_from_rel_path(rel: &Path) -> String {
    let mut parts: Vec<String> = Vec::new();
    for comp in rel.components() {
        if let std::path::Component::Normal(s) = comp
            && let Some(part) = s.to_str()
        {
            parts.push(part.to_owned());
        }
    }
    if let Some(last) = parts.last_mut()
        && let Some(stem) = Path::new(last).file_stem().and_then(|s| s.to_str())
    {
        *last = stem.to_owned();
    }
    parts.join(":")
}

fn truncate_utf8_bytes(text: &str, max_bytes: usize) -> (String, bool) {
    if text.len() <= max_bytes {
        return (text.to_owned(), false);
    }
    let cut = text.floor_char_boundary(max_bytes);
    (text[..cut].to_owned(), true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn precedence_prefers_kith_over_agents_claude_and_global() {
        let home = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();

        // Global skill, agent, command
        fs::create_dir_all(home.path().join("skills/deploy")).unwrap();
        fs::write(
            home.path().join("skills/deploy/SKILL.md"),
            "---\nname: deploy\ndescription: global deploy\n---\nglobal body\n",
        )
        .unwrap();
        fs::create_dir_all(home.path().join("skills/only-global")).unwrap();
        fs::write(
            home.path().join("skills/only-global/SKILL.md"),
            "---\ndescription: global only\n---\nglobal only body\n",
        )
        .unwrap();
        fs::create_dir_all(home.path().join("agents")).unwrap();
        fs::write(
            home.path().join("agents/reviewer.md"),
            "---\ndescription: global reviewer\nmode: auto\ntools:\n  - read\n  - grep\nmax_steps: 12\n---\nGlobal reviewer prompt\n",
        )
        .unwrap();
        fs::create_dir_all(home.path().join("commands")).unwrap();
        fs::write(
            home.path().join("commands/check.md"),
            "---\ndescription: global check\n---\nRun global checks for $ARGUMENTS\n",
        )
        .unwrap();

        // Compat .claude and .agents overrides
        fs::create_dir_all(project.path().join(".claude/skills/deploy")).unwrap();
        fs::write(
            project.path().join(".claude/skills/deploy/SKILL.md"),
            "---\ndescription: claude deploy\n---\nclaude body\n",
        )
        .unwrap();
        fs::create_dir_all(project.path().join(".agents/skills/deploy")).unwrap();
        fs::write(
            project.path().join(".agents/skills/deploy/SKILL.md"),
            "---\ndescription: agents deploy\n---\nagents body\n",
        )
        .unwrap();
        fs::create_dir_all(project.path().join(".agents/skills/compat-only")).unwrap();
        fs::write(
            project.path().join(".agents/skills/compat-only/SKILL.md"),
            "---\ndescription: from .agents\n---\ncompat body\n",
        )
        .unwrap();

        // Project .kith overrides everything
        fs::create_dir_all(project.path().join(".kith/skills/deploy")).unwrap();
        fs::write(
            project.path().join(".kith/skills/deploy/SKILL.md"),
            "---\ndescription: project kith deploy\n---\nproject kith body\n",
        )
        .unwrap();
        fs::create_dir_all(project.path().join(".kith/agents")).unwrap();
        fs::write(
            project.path().join(".kith/agents/reviewer.md"),
            "---\ndescription: project reviewer\ntools: [read, glob]\nmode: auto\n---\nProject reviewer prompt\n",
        )
        .unwrap();
        fs::create_dir_all(project.path().join(".kith/commands/git")).unwrap();
        fs::write(
            project.path().join(".kith/commands/check.md"),
            "---\ndescription: project check\n---\nRun project checks for $ARGUMENTS\n",
        )
        .unwrap();
        fs::write(
            project.path().join(".kith/commands/git/pr.md"),
            "---\ndescription: draft PR\n---\nPrepare a PR summary.\n",
        )
        .unwrap();

        let reg = ExtensionRegistry::discover(Some(home.path()), None, Some(project.path()));

        // Skills precedence
        let deploy = reg.skill("deploy").unwrap();
        assert_eq!(deploy.description, "project kith deploy");
        assert_eq!(deploy.scope, ExtensionScope::Project);
        assert_eq!(deploy.source, ".kith/skills");
        assert_eq!(reg.load_skill_body("deploy").unwrap().1, "project kith body");
        assert_eq!(reg.skill("compat-only").unwrap().source, ".agents/skills");
        assert_eq!(reg.skill("only-global").unwrap().scope, ExtensionScope::Global);

        // System prompt index contains description only, NOT full body!
        let block = reg.render_skills_block();
        assert!(block.contains("Before starting a task, check the skills below."));
        assert!(block.contains("MUST call the `skill` tool"));
        assert!(block.contains("deploy"));
        assert!(block.contains("project kith deploy"));
        assert!(!block.contains("project kith body"));

        // Agents precedence
        let agents = reg.subagent_specs();
        assert_eq!(agents.len(), 1);
        assert_eq!(agents[0].name, "reviewer");
        assert_eq!(agents[0].system_prompt, "Project reviewer prompt");
        assert_eq!(agents[0].tools, Some(vec!["read".into(), "glob".into()]));
        assert_eq!(agents[0].mode, Some(PermissionMode::Auto));

        // Slash commands precedence & expansion
        let exp = reg.expand_slash_command("/check src/lib.rs").unwrap();
        assert_eq!(exp.name, "check");
        assert_eq!(exp.prompt, "Run project checks for src/lib.rs");

        let nested = reg.expand_slash_command("/git:pr focus on tests").unwrap();
        assert_eq!(nested.name, "git:pr");
        assert_eq!(nested.prompt, "Prepare a PR summary.\n\nfocus on tests");

        assert!(reg.expand_slash_command("/nonexistent").is_none());
        assert!(reg.expand_slash_command("normal message").is_none());
    }

    #[test]
    fn expand_slash_command_supports_enabled_skills_and_keeps_command_precedence() {
        let project = tempfile::tempdir().unwrap();
        fs::create_dir_all(project.path().join(".kith/skills/release")).unwrap();
        fs::write(
            project.path().join(".kith/skills/release/SKILL.md"),
            "---\ndescription: Release workflow\n---\nFull release instructions\n",
        )
        .unwrap();
        fs::create_dir_all(project.path().join(".kith/skills/check")).unwrap();
        fs::write(
            project.path().join(".kith/skills/check/SKILL.md"),
            "---\ndescription: Skill check\n---\nSkill body\n",
        )
        .unwrap();
        fs::create_dir_all(project.path().join(".kith/commands")).unwrap();
        fs::write(
            project.path().join(".kith/commands/check.md"),
            "---\ndescription: Command check\n---\nRun command: $ARGUMENTS\n",
        )
        .unwrap();

        let mut reg = ExtensionRegistry::discover(None, None, Some(project.path()));

        // Skill expands without args and with args.
        let bare = reg.expand_slash_command("/release").unwrap();
        assert_eq!(bare.name, "release");
        assert_eq!(bare.prompt, "Use the `skill` tool to load and follow the `release` skill.");

        let with_args = reg.expand_slash_command("/RELEASE v0.2.0").unwrap();
        assert_eq!(with_args.name, "release");
        assert_eq!(
            with_args.prompt,
            "Use the `skill` tool to load and follow the `release` skill for the following request:\n\nv0.2.0"
        );

        // Custom command takes precedence over same-named skill.
        let shadowed = reg.expand_slash_command("/check all").unwrap();
        assert_eq!(shadowed.name, "check");
        assert_eq!(shadowed.prompt, "Run command: all");

        // Disabled skills removed via `retain_skills` do not expand.
        reg.retain_skills(|name| name != "release");
        assert!(reg.expand_slash_command("/release").is_none());
    }

    #[test]
    fn agents_skills_overrides_claude_skills_when_kith_absent() {
        let project = tempfile::tempdir().unwrap();
        fs::create_dir_all(project.path().join(".claude/skills/lint")).unwrap();
        fs::write(project.path().join(".claude/skills/lint/SKILL.md"), "---\ndescription: claude\n---\nc").unwrap();
        fs::create_dir_all(project.path().join(".agents/skills/lint")).unwrap();
        fs::write(project.path().join(".agents/skills/lint/SKILL.md"), "---\ndescription: agents\n---\na").unwrap();

        let reg = ExtensionRegistry::discover(None, None, Some(project.path()));
        assert_eq!(reg.skill("lint").unwrap().description, "agents");
        assert_eq!(reg.skill("lint").unwrap().source, ".agents/skills");
    }

    #[test]
    fn user_home_compat_skill_dirs_are_global_and_rank_below_kith_home() {
        let home = tempfile::tempdir().unwrap();
        let user_home = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();

        // User-level compat skills (~/.claude/skills, ~/.agents/skills)
        fs::create_dir_all(user_home.path().join(".claude/skills/ship")).unwrap();
        fs::write(
            user_home.path().join(".claude/skills/ship/SKILL.md"),
            "---\ndescription: claude ship\n---\nclaude ship body\n",
        )
        .unwrap();
        fs::create_dir_all(user_home.path().join(".agents/skills/ship")).unwrap();
        fs::write(
            user_home.path().join(".agents/skills/ship/SKILL.md"),
            "---\ndescription: agents ship\n---\nagents ship body\n",
        )
        .unwrap();
        fs::create_dir_all(user_home.path().join(".agents/skills/compat-only")).unwrap();
        fs::write(
            user_home.path().join(".agents/skills/compat-only/SKILL.md"),
            "---\ndescription: from ~/.agents\n---\nuser compat body\n",
        )
        .unwrap();
        // Same name in KITH_HOME wins over the user compat dirs
        fs::create_dir_all(home.path().join("skills/ship")).unwrap();
        fs::write(home.path().join("skills/ship/SKILL.md"), "---\ndescription: kith ship\n---\nkith ship body\n")
            .unwrap();
        // Project .kith wins over everything
        fs::create_dir_all(project.path().join(".kith/skills/ship")).unwrap();
        fs::write(
            project.path().join(".kith/skills/ship/SKILL.md"),
            "---\ndescription: project ship\n---\nproject ship body\n",
        )
        .unwrap();

        let reg = ExtensionRegistry::discover(Some(home.path()), Some(user_home.path()), Some(project.path()));
        let ship = reg.skill("ship").unwrap();
        assert_eq!(ship.scope, ExtensionScope::Project);
        assert_eq!(ship.source, ".kith/skills");
        assert_eq!(ship.description, "project ship");

        // Without a project, KITH_HOME wins over the user compat dirs
        let reg = ExtensionRegistry::discover(Some(home.path()), Some(user_home.path()), None);
        let ship = reg.skill("ship").unwrap();
        assert_eq!(ship.scope, ExtensionScope::Global);
        assert_eq!(ship.source, "global");
        assert_eq!(ship.description, "kith ship");

        let compat = reg.skill("compat-only").unwrap();
        assert_eq!(compat.scope, ExtensionScope::Global);
        assert_eq!(compat.source, "~/.agents/skills");
        assert_eq!(compat.description, "from ~/.agents");

        // Without KITH_HOME the user compat dirs still load; .agents beats .claude
        let reg = ExtensionRegistry::discover(None, Some(user_home.path()), None);
        let ship = reg.skill("ship").unwrap();
        assert_eq!(ship.source, "~/.agents/skills");
        assert_eq!(ship.description, "agents ship");
    }

    #[tokio::test]
    async fn skill_tool_loads_body_on_demand_as_read_only() {
        let home = tempfile::tempdir().unwrap();
        fs::create_dir_all(home.path().join("skills/release")).unwrap();
        fs::write(
            home.path().join("skills/release/SKILL.md"),
            "---\nname: release\ndescription: >\n  Multi-line\n  release guide\n---\nStep 1: run just ci\n",
        )
        .unwrap();

        let reg = Arc::new(RwLock::new(ExtensionRegistry::discover(Some(home.path()), None, None)));
        let tool = SkillTool::new(reg);
        let ctx = ToolContext::new(
            kith_protocol::ids::SessionId::new("s1"),
            PathBuf::from("/unrelated/project"),
            tokio_util::sync::CancellationToken::new(),
        );
        let assess = tool.assess(&json!({"name": "release"}), &ctx).unwrap();
        assert_eq!(assess.risk, Risk::ReadOnly);
        assert_eq!(assess.action, "skill.load");

        let out = tool.call(json!({"name": "release"}), &ctx).await.unwrap();
        assert!(!out.is_error);
        assert!(out.content.contains("Step 1: run just ci"));

        let missing = tool.call(json!({"name": "missing"}), &ctx).await.unwrap();
        assert!(missing.is_error);
        assert!(missing.content.contains("release"));
    }
}
