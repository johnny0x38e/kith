//! Windows write-restricted token plus a job object.
//!
//! `WRITE_RESTRICTED` consults restricting SIDs only when the access includes a
//! write, and that check is in addition to the normal token check. The
//! restricting list is a synthetic NT SID (`S-1-5-21-...`), the logon SID, and
//! Everyone. The user SID stays off the list: including it would allow every
//! write the user can already make. A lone `S-1-15-3` capability SID makes
//! `CreateRestrictedToken` return `ERROR_INVALID_PARAMETER`. The logon SID keeps
//! the window station usable; Everyone is the keep-alive group the call expects.
//! Neither has a write ACE on the user profile, so a file write still needs the
//! ACE we add on a writable root. Reads use the normal token. Network traffic is
//! not filtered here; the status line says so.
//!
//! Granting the ACE updates the directory's DACL and is left in place. The SID is
//! not a real account, so other logons do not gain access through it.

use crate::policy::HelperPolicy;
use crate::winquote::quote_windows_arg;
use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr;

use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::Foundation::DuplicateHandle;
use windows_sys::Win32::Foundation::ERROR_PRIVILEGE_NOT_HELD;
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Foundation::HANDLE_FLAG_INHERIT;
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Foundation::SetHandleInformation;
use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
use windows_sys::Win32::Security::ACL;
use windows_sys::Win32::Security::AdjustTokenPrivileges;
use windows_sys::Win32::Security::AllocateAndInitializeSid;
use windows_sys::Win32::Security::Authorization::ACCESS_MODE;
use windows_sys::Win32::Security::Authorization::DENY_ACCESS;
use windows_sys::Win32::Security::Authorization::EXPLICIT_ACCESS_W;
use windows_sys::Win32::Security::Authorization::GRANT_ACCESS;
use windows_sys::Win32::Security::Authorization::GetNamedSecurityInfoW;
use windows_sys::Win32::Security::Authorization::GetSecurityInfo;
use windows_sys::Win32::Security::Authorization::SE_FILE_OBJECT;
use windows_sys::Win32::Security::Authorization::SE_KERNEL_OBJECT;
use windows_sys::Win32::Security::Authorization::SetEntriesInAclW;
use windows_sys::Win32::Security::Authorization::SetNamedSecurityInfoW;
use windows_sys::Win32::Security::Authorization::SetSecurityInfo;
use windows_sys::Win32::Security::Authorization::TRUSTEE_IS_SID;
use windows_sys::Win32::Security::Authorization::TRUSTEE_IS_UNKNOWN;
use windows_sys::Win32::Security::Authorization::TRUSTEE_W;
use windows_sys::Win32::Security::CONTAINER_INHERIT_ACE;
use windows_sys::Win32::Security::CopySid;
use windows_sys::Win32::Security::CreateRestrictedToken;
use windows_sys::Win32::Security::CreateWellKnownSid;
use windows_sys::Win32::Security::DACL_SECURITY_INFORMATION;
use windows_sys::Win32::Security::FreeSid;
use windows_sys::Win32::Security::GetLengthSid;
use windows_sys::Win32::Security::GetTokenInformation;
use windows_sys::Win32::Security::IsTokenRestricted;
use windows_sys::Win32::Security::LUID_AND_ATTRIBUTES;
use windows_sys::Win32::Security::LookupPrivilegeValueW;
use windows_sys::Win32::Security::OBJECT_INHERIT_ACE;
use windows_sys::Win32::Security::PSID;
use windows_sys::Win32::Security::SE_PRIVILEGE_ENABLED;
use windows_sys::Win32::Security::SID_AND_ATTRIBUTES;
use windows_sys::Win32::Security::SID_IDENTIFIER_AUTHORITY;
use windows_sys::Win32::Security::SetTokenInformation;
use windows_sys::Win32::Security::TOKEN_ADJUST_DEFAULT;
use windows_sys::Win32::Security::TOKEN_ADJUST_PRIVILEGES;
use windows_sys::Win32::Security::TOKEN_ASSIGN_PRIMARY;
use windows_sys::Win32::Security::TOKEN_DUPLICATE;
use windows_sys::Win32::Security::TOKEN_GROUPS;
use windows_sys::Win32::Security::TOKEN_PRIVILEGES;
use windows_sys::Win32::Security::TOKEN_QUERY;
use windows_sys::Win32::Security::TokenDefaultDacl;
use windows_sys::Win32::Security::TokenGroups;
use windows_sys::Win32::Security::TokenPrivileges;
use windows_sys::Win32::Storage::FileSystem::FILE_DELETE_CHILD;
use windows_sys::Win32::Storage::FileSystem::FILE_GENERIC_EXECUTE;
use windows_sys::Win32::Storage::FileSystem::FILE_GENERIC_READ;
use windows_sys::Win32::Storage::FileSystem::FILE_GENERIC_WRITE;
use windows_sys::Win32::System::Console::GetStdHandle;
use windows_sys::Win32::System::Console::STD_ERROR_HANDLE;
use windows_sys::Win32::System::Console::STD_INPUT_HANDLE;
use windows_sys::Win32::System::Console::STD_OUTPUT_HANDLE;
use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;
use windows_sys::Win32::System::JobObjects::CreateJobObjectW;
use windows_sys::Win32::System::JobObjects::JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
use windows_sys::Win32::System::JobObjects::JOBOBJECT_EXTENDED_LIMIT_INFORMATION;
use windows_sys::Win32::System::JobObjects::JobObjectExtendedLimitInformation;
use windows_sys::Win32::System::JobObjects::SetInformationJobObject;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
use windows_sys::Win32::System::Threading::CREATE_SUSPENDED;
use windows_sys::Win32::System::Threading::CreateProcessAsUserW;
use windows_sys::Win32::System::Threading::GetCurrentProcess;
use windows_sys::Win32::System::Threading::GetExitCodeProcess;
use windows_sys::Win32::System::Threading::INFINITE;
use windows_sys::Win32::System::Threading::OpenProcessToken;
use windows_sys::Win32::System::Threading::PROCESS_INFORMATION;
use windows_sys::Win32::System::Threading::ResumeThread;
use windows_sys::Win32::System::Threading::STARTF_USESTDHANDLES;
use windows_sys::Win32::System::Threading::STARTUPINFOW;
use windows_sys::Win32::System::Threading::TerminateProcess;
use windows_sys::Win32::System::Threading::WaitForSingleObject;

const DISABLE_MAX_PRIVILEGE: u32 = 0x1;
const LUA_TOKEN: u32 = 0x4;
const WRITE_RESTRICTED: u32 = 0x8;
const DELETE_ACCESS: u32 = 0x0001_0000;
const READ_CONTROL: u32 = 0x0002_0000;
const WRITE_DAC: u32 = 0x0004_0000;
const WRITE_OWNER: u32 = 0x0008_0000;
const CREATE_UNICODE_ENVIRONMENT: u32 = 0x0000_0400;
const GENERIC_ALL: u32 = 0x1000_0000;
const SE_GROUP_LOGON_ID: u32 = 0xC000_0000;
const WIN_WORLD_SID: i32 = 1;
const SECURITY_MAX_SID_SIZE: usize = 68;

struct RestrictedToken {
    handle: HANDLE,
    sid: PSID,
}

pub fn probe() -> io::Result<()> {
    let helper = std::env::current_exe()?;
    let cwd = std::env::current_dir()?;
    let command = [helper.into_os_string(), "--kith-sandbox-helper".into(), "--check-restricted-token".into()];
    match run_restricted(&[], &[], None, &cwd, &command)? {
        0 => Ok(()),
        code => Err(io::Error::other(format!("restricted probe child exited with {code}"))),
    }
}

pub fn check_restricted_token() -> io::Result<()> {
    use std::io::Write;

    // SAFETY: the query handle is valid until CloseHandle and is never shared.
    unsafe {
        let mut token = ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(win_err("OpenProcessToken(probe child)"));
        }
        let restricted = IsTokenRestricted(token) != 0;
        CloseHandle(token);
        if !restricted {
            return Err(io::Error::other("probe child has no restricting SIDs"));
        }
    }
    // Only the child writes the marker. A lost stdout pipe must fail the probe.
    writeln!(io::stdout().lock(), "restricted-token")
}

pub fn run(policy: &HelperPolicy, command: &[OsString]) -> io::Result<i32> {
    run_restricted(
        &policy.writable_roots,
        &policy.read_only_subpaths,
        policy.private_temp_dir.as_deref(),
        &policy.cwd,
        command,
    )
}

fn run_restricted(
    roots: &[std::path::PathBuf],
    read_only_subpaths: &[std::path::PathBuf],
    private_temp_dir: Option<&Path>,
    cwd: &Path,
    command: &[OsString],
) -> io::Result<i32> {
    // Ensure the Kith-private temp directory exists before scanning so the first run creates it,
    // and refuse to grant writes if the temp directory itself was replaced by a symlink, junction,
    // or non-directory.
    if let Some(temp_dir) = private_temp_dir {
        match temp_dir.symlink_metadata() {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(io::Error::other(format!(
                    "private temp directory must not be a symlink or junction: {}",
                    temp_dir.display()
                )));
            }
            Ok(meta) if !meta.file_type().is_dir() => {
                return Err(io::Error::other(format!(
                    "private temp directory is not a directory: {}",
                    temp_dir.display()
                )));
            }
            Ok(_) => {}
            Err(_) => {
                std::fs::create_dir_all(temp_dir)?;
            }
        }
    }
    // Granting the ACE with inheritable entries propagates it to existing children, and
    // the propagation follows symlinks and directory junctions. A link inside any writable
    // root (including the Kith-private temp directory) that resolves outside every root
    // would hand the write ACE to its target, so refuse to start while such a link exists.
    if let Some(path) = crate::reparse::find_escaping_link(roots)? {
        return Err(io::Error::other(format!(
            "writable root contains a symlink or junction that leaves it: {}",
            path.display()
        )));
    }
    let token = create_token()?;
    let result = (|| {
        for root in roots {
            if root.exists() {
                grant_write(token.sid, root)?;
            }
        }
        // Apply explicit DENY ACEs for read-only subpaths (e.g. `.git/hooks`, `.git/config`)
        // after granting writes to the enclosing roots so explicit denies override inherited
        // allow entries for the restricting SID.
        for subpath in read_only_subpaths {
            if subpath.symlink_metadata().is_ok() {
                deny_write(token.sid, subpath)?;
                if let Some(parent) = subpath.parent()
                    && parent.symlink_metadata().is_ok()
                    && !roots.iter().any(|root| same_path(root, parent))
                {
                    deny_delete_child_and_self(token.sid, parent)?;
                }
            }
        }
        if !roots.is_empty() {
            let _ = grant_write(token.sid, Path::new(r"\\.\NUL"));
        }
        grant_stdio(token.sid);
        spawn_restricted(token.handle, command, cwd, private_temp_dir)
    })();
    close_token(token);
    result
}

fn same_path(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(ca), Ok(cb)) => kith_paths::strip_verbatim_prefix(&ca) == kith_paths::strip_verbatim_prefix(&cb),
        _ => a == b,
    }
}

fn close_token(token: RestrictedToken) {
    // SAFETY: both handles were allocated by the calls in `create_token` and are not used again.
    unsafe {
        CloseHandle(token.handle);
        FreeSid(token.sid);
    }
}

fn create_token() -> io::Result<RestrictedToken> {
    // SAFETY: the Win32 calls use handles this function opens and closes on failure.
    // Pointers passed to the APIs are live stack or heap allocations that outlive the call.
    unsafe {
        // CreateProcessAsUserW allows a restricted version of the caller's own primary
        // token without SeAssignPrimaryTokenPrivilege. Restrict that token directly.
        // CreateRestrictedToken carries the input handle's access rights to the new handle.
        let mut primary: HANDLE = ptr::null_mut();
        let access =
            TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY | TOKEN_ADJUST_DEFAULT | TOKEN_ADJUST_PRIVILEGES;
        if OpenProcessToken(GetCurrentProcess(), access, &mut primary) == 0 {
            return Err(win_err("OpenProcessToken"));
        }

        let sid = match allocate_cap_sid() {
            Ok(sid) => sid,
            Err(err) => {
                CloseHandle(primary);
                return Err(err);
            }
        };
        let mut logon = match logon_sid(primary) {
            Ok(bytes) => bytes,
            Err(err) => {
                FreeSid(sid);
                CloseHandle(primary);
                return Err(err);
            }
        };
        let mut everyone = match world_sid() {
            Ok(bytes) => bytes,
            Err(err) => {
                FreeSid(sid);
                CloseHandle(primary);
                return Err(err);
            }
        };
        // Order matches the known-good call: synthetic SID, logon SID, Everyone.
        let mut entries = [
            SID_AND_ATTRIBUTES { Sid: sid, Attributes: 0 },
            SID_AND_ATTRIBUTES { Sid: logon.as_mut_ptr().cast(), Attributes: 0 },
            SID_AND_ATTRIBUTES { Sid: everyone.as_mut_ptr().cast(), Attributes: 0 },
        ];
        let restricted = match restrict_token(primary, &mut entries) {
            Ok(handle) => handle,
            Err(err) => {
                FreeSid(sid);
                CloseHandle(primary);
                return Err(err);
            }
        };
        CloseHandle(primary);
        if let Err(err) = set_default_dacl(restricted, logon.as_mut_ptr().cast()) {
            FreeSid(sid);
            CloseHandle(restricted);
            return Err(err);
        }
        if let Err(err) = enable_traverse(restricted) {
            FreeSid(sid);
            CloseHandle(restricted);
            return Err(err);
        }
        Ok(RestrictedToken { handle: restricted, sid })
    }
}

fn allocate_cap_sid() -> io::Result<PSID> {
    // S-1-5-21-19841984-1-1-2. Domain-shaped, not a real account, and not an
    // AppContainer capability SID. Only the ACEs we add grant it access.
    // The final sub-authority was bumped from 1 to 2 when the sandbox moved off the shared
    // `%TEMP%` directory so leftover write ACEs from older versions no longer grant access.
    // SAFETY: the SID is freed with FreeSid by the caller.
    unsafe {
        let authority = SID_IDENTIFIER_AUTHORITY { Value: [0, 0, 0, 0, 0, 5] };
        let mut sid: PSID = ptr::null_mut();
        if AllocateAndInitializeSid(&authority, 5, 21, 19_841_984, 1, 1, 2, 0, 0, 0, &mut sid) == 0 {
            return Err(win_err("AllocateAndInitializeSid"));
        }
        Ok(sid)
    }
}

fn restrict_token(primary: HANDLE, entries: &mut [SID_AND_ATTRIBUTES]) -> io::Result<HANDLE> {
    // SAFETY: `primary` is a live primary token and `entries` outlives the call.
    unsafe {
        let attempts = [DISABLE_MAX_PRIVILEGE | WRITE_RESTRICTED, DISABLE_MAX_PRIVILEGE | LUA_TOKEN | WRITE_RESTRICTED];
        let mut last = 0u32;
        for flags in attempts {
            let mut restricted: HANDLE = ptr::null_mut();
            if CreateRestrictedToken(
                primary,
                flags,
                0,
                ptr::null(),
                0,
                ptr::null(),
                entries.len() as u32,
                entries.as_mut_ptr(),
                &mut restricted,
            ) != 0
            {
                return Ok(restricted);
            }
            last = GetLastError();
            if last != 87 {
                break;
            }
        }
        Err(io::Error::other(format!("CreateRestrictedToken failed ({last})")))
    }
}

fn logon_sid(token: HANDLE) -> io::Result<Vec<u8>> {
    // SAFETY: `token` has TOKEN_QUERY. SID bytes are copied out of the group buffer
    // before that buffer is dropped.
    unsafe {
        let mut needed = 0u32;
        GetTokenInformation(token, TokenGroups, ptr::null_mut(), 0, &mut needed);
        if !(4..=1_048_576).contains(&needed) {
            return Err(io::Error::other("token has no group list"));
        }
        let mut buffer = vec![0u8; needed as usize];
        if GetTokenInformation(token, TokenGroups, buffer.as_mut_ptr().cast(), needed, &mut needed) == 0 {
            return Err(win_err("GetTokenInformation"));
        }
        let usable = (needed as usize).min(buffer.len());
        let count = u32::from_ne_bytes([buffer[0], buffer[1], buffer[2], buffer[3]]) as usize;
        let offset = std::mem::offset_of!(TOKEN_GROUPS, Groups);
        let stride = std::mem::size_of::<SID_AND_ATTRIBUTES>();
        let limit = usable.saturating_sub(offset) / stride;
        for index in 0..count.min(limit) {
            let start = offset + index * stride;
            let entry = std::ptr::read_unaligned(buffer[start..].as_ptr().cast::<SID_AND_ATTRIBUTES>());
            if entry.Attributes & SE_GROUP_LOGON_ID == SE_GROUP_LOGON_ID && !entry.Sid.is_null() {
                return copy_sid(entry.Sid);
            }
        }
        Err(io::Error::other("logon SID is not on the token"))
    }
}

fn world_sid() -> io::Result<Vec<u8>> {
    // SAFETY: the buffer is sized by the first call and written by the second.
    unsafe {
        let mut size = 0u32;
        CreateWellKnownSid(WIN_WORLD_SID, ptr::null_mut(), ptr::null_mut(), &mut size);
        if size == 0 || size as usize > SECURITY_MAX_SID_SIZE {
            return Err(win_err("CreateWellKnownSid"));
        }
        let mut buf = vec![0u8; size as usize];
        if CreateWellKnownSid(WIN_WORLD_SID, ptr::null_mut(), buf.as_mut_ptr().cast(), &mut size) == 0 {
            return Err(win_err("CreateWellKnownSid"));
        }
        Ok(buf)
    }
}

fn copy_sid(sid: PSID) -> io::Result<Vec<u8>> {
    // SAFETY: `sid` is a live SID. The copy is a fresh buffer the caller owns.
    unsafe {
        let len = GetLengthSid(sid) as usize;
        if len == 0 || len > SECURITY_MAX_SID_SIZE {
            return Err(io::Error::other("invalid SID length"));
        }
        let mut buf = vec![0u8; len];
        if CopySid(len as u32, buf.as_mut_ptr().cast(), sid) == 0 {
            return Err(win_err("CopySid"));
        }
        Ok(buf)
    }
}

fn set_default_dacl(token: HANDLE, logon: PSID) -> io::Result<()> {
    // Objects the child creates stay inside this logon. Owner Rights blocks the
    // implicit WRITE_DAC the owner would otherwise keep.
    // SAFETY: both SIDs outlive SetEntriesInAclW, which copies them into the ACL.
    unsafe {
        let authority = SID_IDENTIFIER_AUTHORITY { Value: [0, 0, 0, 0, 0, 3] };
        let mut owner_rights: PSID = ptr::null_mut();
        if AllocateAndInitializeSid(&authority, 1, 4, 0, 0, 0, 0, 0, 0, 0, &mut owner_rights) == 0 {
            return Err(win_err("AllocateAndInitializeSid"));
        }
        let mut entries = [explicit(logon, GENERIC_ALL, 0), explicit(owner_rights, READ_CONTROL, 0)];
        let mut new_dacl: *mut ACL = ptr::null_mut();
        let merged = SetEntriesInAclW(entries.len() as u32, entries.as_mut_ptr(), ptr::null_mut(), &mut new_dacl);
        FreeSid(owner_rights);
        if merged != ERROR_SUCCESS {
            return Err(io::Error::other(format!("SetEntriesInAclW failed ({merged})")));
        }
        #[repr(C)]
        struct TokenDefaultDaclInfo {
            default_dacl: *mut ACL,
        }
        let mut info = TokenDefaultDaclInfo { default_dacl: new_dacl };
        let ok = SetTokenInformation(
            token,
            TokenDefaultDacl,
            (&mut info as *mut TokenDefaultDaclInfo).cast(),
            std::mem::size_of::<TokenDefaultDaclInfo>() as u32,
        );
        if !new_dacl.is_null() {
            LocalFree(new_dacl.cast());
        }
        if ok == 0 {
            return Err(win_err("SetTokenInformation"));
        }
        Ok(())
    }
}

fn grant_stdio(sid: PSID) {
    // SAFETY: the standard-handle values are only passed to security calls when they
    // are neither null nor INVALID_HANDLE_VALUE.
    unsafe {
        for standard in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            let handle = GetStdHandle(standard);
            if handle.is_null() || handle == INVALID_HANDLE_VALUE {
                continue;
            }
            if grant_handle(sid, handle).is_err() {
                let mut writable: HANDLE = ptr::null_mut();
                let access = WRITE_DAC | READ_CONTROL;
                if DuplicateHandle(GetCurrentProcess(), handle, GetCurrentProcess(), &mut writable, access, 0, 0) != 0
                    && !writable.is_null()
                {
                    let _ = grant_handle(sid, writable);
                    CloseHandle(writable);
                }
            }
        }
    }
}

fn grant_handle(sid: PSID, handle: HANDLE) -> io::Result<()> {
    // SAFETY: `handle` is a live kernel object and `sid` outlives the ACL update.
    unsafe {
        let mut dacl: *mut ACL = ptr::null_mut();
        let mut descriptor: *mut core::ffi::c_void = ptr::null_mut();
        let query = GetSecurityInfo(
            handle,
            SE_KERNEL_OBJECT,
            DACL_SECURITY_INFORMATION,
            ptr::null_mut(),
            ptr::null_mut(),
            &mut dacl,
            ptr::null_mut(),
            &mut descriptor,
        );
        if query != ERROR_SUCCESS {
            return Err(io::Error::other(format!("GetSecurityInfo failed ({query})")));
        }
        let access = FILE_GENERIC_READ | FILE_GENERIC_WRITE | FILE_GENERIC_EXECUTE | DELETE_ACCESS;
        let mut entries = [explicit(sid, access, 0)];
        let mut new_dacl: *mut ACL = ptr::null_mut();
        let merged = SetEntriesInAclW(1, entries.as_mut_ptr(), dacl, &mut new_dacl);
        if merged != ERROR_SUCCESS {
            if !descriptor.is_null() {
                LocalFree(descriptor.cast());
            }
            return Err(io::Error::other(format!("SetEntriesInAclW failed ({merged})")));
        }
        let set = SetSecurityInfo(
            handle,
            SE_KERNEL_OBJECT,
            DACL_SECURITY_INFORMATION,
            ptr::null_mut(),
            ptr::null_mut(),
            new_dacl,
            ptr::null_mut(),
        );
        if !new_dacl.is_null() {
            LocalFree(new_dacl.cast());
        }
        if !descriptor.is_null() {
            LocalFree(descriptor.cast());
        }
        if set != ERROR_SUCCESS {
            return Err(io::Error::other(format!("SetSecurityInfo failed ({set})")));
        }
        Ok(())
    }
}

fn start_suspended(
    token: HANDLE,
    cmdline: &mut [u16],
    cwd: &[u16],
    env_block: Option<&[u16]>,
) -> io::Result<PROCESS_INFORMATION> {
    // SAFETY: the token and standard handles remain open for the call. Both strings
    // and the optional Unicode environment block are NUL-terminated, and
    // CreateProcessAsUserW may modify the command buffer.
    unsafe {
        let mut si: STARTUPINFOW = std::mem::zeroed();
        si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
        si.dwFlags = STARTF_USESTDHANDLES;
        si.hStdInput = GetStdHandle(STD_INPUT_HANDLE);
        si.hStdOutput = GetStdHandle(STD_OUTPUT_HANDLE);
        si.hStdError = GetStdHandle(STD_ERROR_HANDLE);
        let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
        let (flags, env_ptr) = match env_block {
            Some(block) => (CREATE_SUSPENDED | CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT, block.as_ptr().cast()),
            None => (CREATE_SUSPENDED | CREATE_NO_WINDOW, ptr::null()),
        };
        if CreateProcessAsUserW(
            token,
            ptr::null(),
            cmdline.as_mut_ptr(),
            ptr::null(),
            ptr::null(),
            1,
            flags,
            env_ptr,
            cwd.as_ptr(),
            &si,
            &mut pi,
        ) == 0
        {
            let code = GetLastError();
            let detail = if code == ERROR_PRIVILEGE_NOT_HELD {
                let caller = caller_privileges().unwrap_or_else(|err| format!("privilege query failed: {err}"));
                format!(" (ERROR_PRIVILEGE_NOT_HELD, caller: {caller})")
            } else {
                String::new()
            };
            return Err(io::Error::other(format!("CreateProcessAsUserW failed ({code}){detail}")));
        }
        Ok(pi)
    }
}

fn caller_privileges() -> io::Result<String> {
    // SAFETY: query only the helper's primary token. The buffer is aligned for
    // TOKEN_PRIVILEGES and each entry is bounds-checked before reading it.
    unsafe {
        let mut token = ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(win_err("OpenProcessToken(caller)"));
        }
        let mut bytes = 0;
        GetTokenInformation(token, TokenPrivileges, ptr::null_mut(), 0, &mut bytes);
        if !(4..=1_048_576).contains(&bytes) {
            let err = win_err("GetTokenInformation(TokenPrivileges size)");
            CloseHandle(token);
            return Err(err);
        }
        let mut buffer = vec![0u32; (bytes as usize).div_ceil(4)];
        let ok = GetTokenInformation(token, TokenPrivileges, buffer.as_mut_ptr().cast(), bytes, &mut bytes);
        let code = GetLastError();
        CloseHandle(token);
        if ok == 0 {
            return Err(io::Error::other(format!("GetTokenInformation(TokenPrivileges) failed ({code})")));
        }
        let offset = std::mem::offset_of!(TOKEN_PRIVILEGES, Privileges);
        let size = std::mem::size_of::<LUID_AND_ATTRIBUTES>();
        let used = (bytes as usize).min(std::mem::size_of_val(buffer.as_slice()));
        let count = (buffer[0] as usize).min(used.saturating_sub(offset) / size);
        let entries = buffer.as_ptr().cast::<u8>().add(offset).cast::<LUID_AND_ATTRIBUTES>();
        let mut states = Vec::new();
        for name in ["SeAssignPrimaryTokenPrivilege", "SeIncreaseQuotaPrivilege"] {
            let mut luid = windows_sys::Win32::Foundation::LUID { LowPart: 0, HighPart: 0 };
            if LookupPrivilegeValueW(ptr::null(), wide(name).as_ptr(), &mut luid) == 0 {
                return Err(win_err("LookupPrivilegeValueW"));
            }
            let mut state = "absent";
            for index in 0..count {
                let entry = entries.add(index).read_unaligned();
                if entry.Luid.LowPart == luid.LowPart && entry.Luid.HighPart == luid.HighPart {
                    state = if entry.Attributes & SE_PRIVILEGE_ENABLED != 0 { "enabled" } else { "disabled" };
                    break;
                }
            }
            states.push(format!("{name}={state}"));
        }
        Ok(states.join(", "))
    }
}

fn mark_stdio_inheritable() -> io::Result<()> {
    // SAFETY: standard handles are passed on only when they are real handles.
    unsafe {
        for standard in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            let handle = GetStdHandle(standard);
            if handle.is_null() || handle == INVALID_HANDLE_VALUE {
                continue;
            }
            if SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) == 0
                && standard != STD_INPUT_HANDLE
            {
                return Err(win_err("SetHandleInformation(stdout/stderr)"));
            }
        }
    }
    Ok(())
}

fn enable_traverse(token: HANDLE) -> io::Result<()> {
    // SAFETY: `token` is a live restricted token. The privilege name is a null-terminated
    // UTF-16 literal and the privilege struct is fully initialized.
    unsafe {
        let name: Vec<u16> = "SeChangeNotifyPrivilege\0".encode_utf16().collect();
        let mut luid = windows_sys::Win32::Foundation::LUID { LowPart: 0, HighPart: 0 };
        if LookupPrivilegeValueW(ptr::null(), name.as_ptr(), &mut luid) == 0 {
            return Err(win_err("LookupPrivilegeValueW"));
        }
        let privileges = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES { Luid: luid, Attributes: SE_PRIVILEGE_ENABLED }],
        };
        if AdjustTokenPrivileges(token, 0, &privileges, 0, ptr::null_mut(), ptr::null_mut()) == 0 {
            return Err(win_err("AdjustTokenPrivileges"));
        }
        if GetLastError() != ERROR_SUCCESS {
            return Err(win_err("AdjustTokenPrivileges"));
        }
        Ok(())
    }
}

fn grant_write(sid: PSID, path: &Path) -> io::Result<()> {
    // Omit FILE_DELETE_CHILD: normal children inherit DELETE directly, while protected
    // subdirectories such as `.git` cannot be deleted or renamed away via the enclosing root.
    let access = FILE_GENERIC_READ | FILE_GENERIC_WRITE | FILE_GENERIC_EXECUTE | DELETE_ACCESS;
    let mut entries = vec![explicit(sid, access, 0)];
    if path.is_dir() {
        entries.push(explicit(sid, access, OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE));
    }
    apply_dacl_entries(path, &mut entries)
}

fn deny_write(sid: PSID, path: &Path) -> io::Result<()> {
    let access = FILE_GENERIC_WRITE | DELETE_ACCESS | FILE_DELETE_CHILD | WRITE_DAC | WRITE_OWNER;
    let mut entries = vec![explicit_with_mode(sid, DENY_ACCESS, access, 0)];
    if path.is_dir() {
        entries.push(explicit_with_mode(sid, DENY_ACCESS, access, OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE));
    }
    apply_dacl_entries(path, &mut entries)
}

fn deny_delete_child_and_self(sid: PSID, parent: &Path) -> io::Result<()> {
    // Non-inheritable: blocks deleting or renaming protected children via the parent directory
    // and blocks deleting/renaming the parent directory itself, while normal sibling files
    // (e.g. `.git/index.lock`) keep their own inherited DELETE right.
    let access = FILE_DELETE_CHILD | DELETE_ACCESS | WRITE_DAC | WRITE_OWNER;
    let mut entries = [explicit_with_mode(sid, DENY_ACCESS, access, 0)];
    apply_dacl_entries(parent, &mut entries)
}

fn apply_dacl_entries(path: &Path, entries: &mut [EXPLICIT_ACCESS_W]) -> io::Result<()> {
    let wide = wide_path(path);
    // SAFETY: `wide` and `entries` outlive the security calls. The returned descriptor is
    // freed with LocalFree before this function returns.
    unsafe {
        let mut dacl: *mut ACL = ptr::null_mut();
        let mut descriptor: *mut core::ffi::c_void = ptr::null_mut();
        let query = GetNamedSecurityInfoW(
            wide.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            ptr::null_mut(),
            ptr::null_mut(),
            &mut dacl,
            ptr::null_mut(),
            &mut descriptor,
        );
        if query != ERROR_SUCCESS {
            return Err(io::Error::other(format!("GetNamedSecurityInfoW failed ({query}) for {}", path.display())));
        }
        let mut new_dacl: *mut ACL = ptr::null_mut();
        let merged = SetEntriesInAclW(entries.len() as u32, entries.as_mut_ptr(), dacl, &mut new_dacl);
        if merged != ERROR_SUCCESS {
            if !descriptor.is_null() {
                LocalFree(descriptor as *mut _);
            }
            return Err(io::Error::other(format!("SetEntriesInAclW failed ({merged})")));
        }
        let set = SetNamedSecurityInfoW(
            wide.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            ptr::null_mut(),
            ptr::null_mut(),
            new_dacl,
            ptr::null_mut(),
        );
        if !new_dacl.is_null() {
            LocalFree(new_dacl as *mut _);
        }
        if !descriptor.is_null() {
            LocalFree(descriptor as *mut _);
        }
        if set != ERROR_SUCCESS {
            return Err(io::Error::other(format!("SetNamedSecurityInfoW failed ({set}) for {}", path.display())));
        }
        Ok(())
    }
}

fn explicit(sid: PSID, access: u32, inheritance: u32) -> EXPLICIT_ACCESS_W {
    explicit_with_mode(sid, GRANT_ACCESS, access, inheritance)
}

fn explicit_with_mode(sid: PSID, mode: ACCESS_MODE, access: u32, inheritance: u32) -> EXPLICIT_ACCESS_W {
    EXPLICIT_ACCESS_W {
        grfAccessPermissions: access,
        grfAccessMode: mode,
        grfInheritance: inheritance,
        Trustee: TRUSTEE_W {
            pMultipleTrustee: ptr::null_mut(),
            MultipleTrusteeOperation: 0,
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: TRUSTEE_IS_UNKNOWN,
            ptstrName: sid as *mut u16,
        },
    }
}

fn build_env_block_with_temp(temp_dir: &Path) -> Vec<u16> {
    let clean = kith_paths::strip_verbatim_prefix(temp_dir);
    let temp_val = clean.into_os_string();
    let mut vars: Vec<(OsString, OsString)> = std::env::vars_os()
        .filter(|(k, _)| {
            let Some(name) = k.to_str() else { return true };
            !name.eq_ignore_ascii_case("TEMP") && !name.eq_ignore_ascii_case("TMP")
        })
        .collect();
    vars.push((OsString::from("TEMP"), temp_val.clone()));
    vars.push((OsString::from("TMP"), temp_val));
    vars.sort_by(|(a, _), (b, _)| {
        a.to_string_lossy().to_ascii_uppercase().cmp(&b.to_string_lossy().to_ascii_uppercase())
    });
    let mut block: Vec<u16> = Vec::new();
    for (k, v) in vars {
        block.extend(k.encode_wide());
        block.push(b'=' as u16);
        block.extend(v.encode_wide());
        block.push(0);
    }
    block.push(0);
    block
}

fn spawn_restricted(
    token: HANDLE,
    command: &[OsString],
    cwd: &Path,
    private_temp_dir: Option<&Path>,
) -> io::Result<i32> {
    let mut parts = Vec::with_capacity(command.len());
    for arg in command {
        let text = arg.to_str().ok_or_else(|| io::Error::other("command argument is not UTF-8"))?;
        parts.push(quote_windows_arg(text));
    }
    let mut cmdline = wide(&parts.join(" "));
    let cwd_clean = kith_paths::strip_verbatim_prefix(cwd);
    let cwd_wide = wide_path(&cwd_clean);
    let env_block = private_temp_dir.map(build_env_block_with_temp);
    mark_stdio_inheritable()?;
    let pi = start_suspended(token, &mut cmdline, &cwd_wide, env_block.as_deref())?;
    // SAFETY: a successful suspended launch transfers the process and thread handles
    // to us. The job handle, when assigned, stays live until the child exits.
    unsafe {
        let mut job_to_close: HANDLE = ptr::null_mut();
        let job = CreateJobObjectW(ptr::null(), ptr::null());
        if !job.is_null() {
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let set = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &limits as *const _ as *const _,
                std::mem::size_of_val(&limits) as u32,
            );
            // A process that is already in a job may refuse a second one. The token still
            // confines writes in that case, so keep going.
            if set != 0 && AssignProcessToJobObject(job, pi.hProcess) != 0 {
                job_to_close = job;
            } else {
                CloseHandle(job);
            }
        }
        if ResumeThread(pi.hThread) == u32::MAX {
            let err = win_err("ResumeThread");
            TerminateProcess(pi.hProcess, 1);
            if !job_to_close.is_null() {
                CloseHandle(job_to_close);
            }
            CloseHandle(pi.hThread);
            CloseHandle(pi.hProcess);
            return Err(err);
        }
        let waited = WaitForSingleObject(pi.hProcess, INFINITE);
        let mut code = 1u32;
        if waited == WAIT_OBJECT_0 {
            GetExitCodeProcess(pi.hProcess, &mut code);
        }
        CloseHandle(pi.hThread);
        CloseHandle(pi.hProcess);
        if !job_to_close.is_null() {
            CloseHandle(job_to_close);
        }
        Ok(code as i32)
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn wide_path(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
}

fn win_err(step: &str) -> io::Error {
    // SAFETY: GetLastError reads thread-local state and has no pointer arguments.
    let code = unsafe { GetLastError() };
    io::Error::other(format!("{step} failed ({code})"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn restricted_token_diagnostics_report_caller_privileges() {
        let detail = super::caller_privileges().unwrap();
        for name in ["SeAssignPrimaryTokenPrivilege", "SeIncreaseQuotaPrivilege"] {
            assert!(detail.contains(&format!("{name}=")), "{detail}");
        }
    }

    #[test]
    fn env_block_overrides_temp_and_tmp_to_private_dir() {
        let dir = std::path::Path::new(r"C:\kith-private-tmp");
        let block = super::build_env_block_with_temp(dir);
        assert!(block.ends_with(&[0, 0]));
        let decoded = String::from_utf16(&block).unwrap();
        let entries: Vec<&str> = decoded.split('\0').filter(|s| !s.is_empty()).collect();
        assert!(entries.iter().any(|e| *e == r"TEMP=C:\kith-private-tmp"), "{entries:?}");
        assert!(entries.iter().any(|e| *e == r"TMP=C:\kith-private-tmp"), "{entries:?}");
        assert_eq!(entries.iter().filter(|e| e.to_ascii_uppercase().starts_with("TEMP=")).count(), 1);
        assert_eq!(entries.iter().filter(|e| e.to_ascii_uppercase().starts_with("TMP=")).count(), 1);
    }
}
