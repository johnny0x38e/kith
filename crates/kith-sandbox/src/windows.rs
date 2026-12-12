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
use windows_sys::Win32::Security::DuplicateTokenEx;
use windows_sys::Win32::Security::FreeSid;
use windows_sys::Win32::Security::GetLengthSid;
use windows_sys::Win32::Security::GetTokenInformation;
use windows_sys::Win32::Security::LookupPrivilegeValueW;
use windows_sys::Win32::Security::OBJECT_INHERIT_ACE;
use windows_sys::Win32::Security::PSID;
use windows_sys::Win32::Security::SE_PRIVILEGE_ENABLED;
use windows_sys::Win32::Security::SECURITY_IMPERSONATION_LEVEL;
use windows_sys::Win32::Security::SID_AND_ATTRIBUTES;
use windows_sys::Win32::Security::SID_IDENTIFIER_AUTHORITY;
use windows_sys::Win32::Security::SecurityImpersonation;
use windows_sys::Win32::Security::SetTokenInformation;
use windows_sys::Win32::Security::TOKEN_ADJUST_DEFAULT;
use windows_sys::Win32::Security::TOKEN_ADJUST_PRIVILEGES;
use windows_sys::Win32::Security::TOKEN_ADJUST_SESSIONID;
use windows_sys::Win32::Security::TOKEN_ASSIGN_PRIMARY;
use windows_sys::Win32::Security::TOKEN_DUPLICATE;
use windows_sys::Win32::Security::TOKEN_GROUPS;
use windows_sys::Win32::Security::TOKEN_IMPERSONATE;
use windows_sys::Win32::Security::TOKEN_PRIVILEGES;
use windows_sys::Win32::Security::TOKEN_QUERY;
use windows_sys::Win32::Security::TOKEN_TYPE;
use windows_sys::Win32::Security::TokenDefaultDacl;
use windows_sys::Win32::Security::TokenGroups;
use windows_sys::Win32::Security::TokenPrimary;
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
use windows_sys::Win32::System::Threading::CreateProcessWithTokenW;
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
const GENERIC_ALL: u32 = 0x1000_0000;
const SE_GROUP_LOGON_ID: u32 = 0xC000_0000;
const WIN_WORLD_SID: i32 = 1;
const SECURITY_MAX_SID_SIZE: usize = 68;

struct RestrictedToken {
    handle: HANDLE,
    sid: PSID,
}

pub fn probe() -> io::Result<()> {
    let token = create_token()?;
    close_token(token);
    Ok(())
}

pub fn run(policy: &HelperPolicy, command: &[OsString]) -> io::Result<i32> {
    let token = create_token()?;
    let result = (|| {
        for root in &policy.writable_roots {
            if root.exists() {
                grant_write(token.sid, root)?;
            }
        }
        let _ = grant_write(token.sid, Path::new(r"\\.\NUL"));
        grant_stdio(token.sid);
        spawn_restricted(token.handle, command, &policy.cwd)
    })();
    close_token(token);
    result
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
        let mut process_token: HANDLE = ptr::null_mut();
        let access = TOKEN_DUPLICATE | TOKEN_QUERY;
        if OpenProcessToken(GetCurrentProcess(), access, &mut process_token) == 0 {
            return Err(win_err("OpenProcessToken"));
        }
        let mut primary: HANDLE = ptr::null_mut();
        let desired = TOKEN_ASSIGN_PRIMARY
            | TOKEN_DUPLICATE
            | TOKEN_QUERY
            | TOKEN_IMPERSONATE
            | TOKEN_ADJUST_DEFAULT
            | TOKEN_ADJUST_PRIVILEGES
            | TOKEN_ADJUST_SESSIONID;
        if DuplicateTokenEx(
            process_token,
            desired,
            ptr::null(),
            SecurityImpersonation as SECURITY_IMPERSONATION_LEVEL,
            TokenPrimary as TOKEN_TYPE,
            &mut primary,
        ) == 0
        {
            CloseHandle(process_token);
            return Err(win_err("DuplicateTokenEx"));
        }
        CloseHandle(process_token);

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
    // S-1-5-21-19841984-1-1-1. Domain-shaped, not a real account, and not an
    // AppContainer capability SID. Only the ACEs we add grant it access.
    // SAFETY: the SID is freed with FreeSid by the caller.
    unsafe {
        let authority = SID_IDENTIFIER_AUTHORITY { Value: [0, 0, 0, 0, 0, 5] };
        let mut sid: PSID = ptr::null_mut();
        if AllocateAndInitializeSid(&authority, 5, 21, 19_841_984, 1, 1, 1, 0, 0, 0, &mut sid) == 0 {
            return Err(win_err("AllocateAndInitializeSid"));
        }
        Ok(sid)
    }
}

fn restrict_token(primary: HANDLE, entries: &mut [SID_AND_ATTRIBUTES]) -> io::Result<HANDLE> {
    // SAFETY: `primary` is a live primary token and `entries` outlives the call.
    // `LUA_TOKEN` lowers integrity. Creating that token from a higher-integrity
    // process makes `CreateProcessWithTokenW` return access denied, and the write
    // restriction does not need it. Use it only when the plain restricted token is rejected.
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
    desktop: &mut [u16],
) -> io::Result<PROCESS_INFORMATION> {
    // (CreateProcessWithTokenW, inherit standard handles, pin the desktop, hide the console)
    let attempts = [
        (false, true, true, false),
        (true, true, true, false),
        (true, false, false, true),
        (false, false, false, true),
    ];
    let mut failures = Vec::new();
    // SAFETY: `token` is a live primary token. `cmdline`, `cwd`, and `desktop` outlive the calls.
    unsafe {
        for (with_token, inherit_stdio, use_desktop, no_window) in attempts {
            let mut si: STARTUPINFOW = std::mem::zeroed();
            si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
            if inherit_stdio {
                si.dwFlags = STARTF_USESTDHANDLES;
                si.hStdInput = GetStdHandle(STD_INPUT_HANDLE);
                si.hStdOutput = GetStdHandle(STD_OUTPUT_HANDLE);
                si.hStdError = GetStdHandle(STD_ERROR_HANDLE);
            }
            if use_desktop {
                si.lpDesktop = desktop.as_mut_ptr();
            }
            let mut flags = CREATE_SUSPENDED;
            if no_window {
                flags |= CREATE_NO_WINDOW;
            }
            let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
            let inherit = i32::from(inherit_stdio);
            let created = if with_token {
                CreateProcessWithTokenW(
                    token,
                    0,
                    ptr::null(),
                    cmdline.as_mut_ptr(),
                    flags,
                    ptr::null(),
                    cwd.as_ptr(),
                    &si,
                    &mut pi,
                )
            } else {
                CreateProcessAsUserW(
                    token,
                    ptr::null(),
                    cmdline.as_mut_ptr(),
                    ptr::null(),
                    ptr::null(),
                    inherit,
                    flags,
                    ptr::null(),
                    cwd.as_ptr(),
                    &si,
                    &mut pi,
                )
            };
            if created != 0 {
                return Ok(pi);
            }
            let api = if with_token { "CreateProcessWithTokenW" } else { "CreateProcessAsUserW" };
            failures.push(format!("{api} failed ({})", GetLastError()));
        }
    }
    Err(io::Error::other(failures.join("; ")))
}

fn enable_spawn_privileges() {
    // Missing privileges are not fatal here. The create-process call reports which one is absent.
    for name in ["SeIncreaseQuotaPrivilege", "SeAssignPrimaryTokenPrivilege", "SeImpersonatePrivilege"] {
        let _ = enable_process_privilege(name);
    }
}

fn enable_process_privilege(name: &str) -> io::Result<()> {
    // SAFETY: the process token is closed before return. The privilege name is null-terminated.
    unsafe {
        let mut token: HANDLE = ptr::null_mut();
        let access = TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY;
        if OpenProcessToken(GetCurrentProcess(), access, &mut token) == 0 {
            return Err(win_err("OpenProcessToken"));
        }
        let wide = wide(name);
        let mut luid = windows_sys::Win32::Foundation::LUID { LowPart: 0, HighPart: 0 };
        if LookupPrivilegeValueW(ptr::null(), wide.as_ptr(), &mut luid) == 0 {
            CloseHandle(token);
            return Err(win_err("LookupPrivilegeValueW"));
        }
        let privileges = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [windows_sys::Win32::Security::LUID_AND_ATTRIBUTES {
                Luid: luid,
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
        };
        let adjusted = AdjustTokenPrivileges(token, 0, &privileges, 0, ptr::null_mut(), ptr::null_mut());
        let err = GetLastError();
        CloseHandle(token);
        if adjusted == 0 || err != ERROR_SUCCESS {
            return Err(io::Error::other(format!("AdjustTokenPrivileges failed ({err}) for {name}")));
        }
        Ok(())
    }
}

fn mark_stdio_inheritable() {
    // SAFETY: standard handles are passed on only when they are real handles.
    unsafe {
        for standard in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            let handle = GetStdHandle(standard);
            if handle.is_null() || handle == INVALID_HANDLE_VALUE {
                continue;
            }
            let _ = SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT);
        }
    }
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
            Privileges: [windows_sys::Win32::Security::LUID_AND_ATTRIBUTES {
                Luid: luid,
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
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
    let wide = wide_path(path);
    let access = FILE_GENERIC_READ | FILE_GENERIC_WRITE | FILE_GENERIC_EXECUTE | DELETE_ACCESS | FILE_DELETE_CHILD;
    let mut entries = vec![explicit(sid, access, 0)];
    if path.is_dir() {
        entries.push(explicit(sid, access, OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE));
    }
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
    EXPLICIT_ACCESS_W {
        grfAccessPermissions: access,
        grfAccessMode: GRANT_ACCESS,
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

fn spawn_restricted(token: HANDLE, command: &[OsString], cwd: &Path) -> io::Result<i32> {
    let mut parts = Vec::with_capacity(command.len());
    for arg in command {
        let text = arg.to_str().ok_or_else(|| io::Error::other("command argument is not UTF-8"))?;
        parts.push(quote_windows_arg(text));
    }
    let mut cmdline = wide(&parts.join(" "));
    let cwd_wide = wide_path(cwd);
    let mut desktop: Vec<u16> = wide("winsta0\\default");
    // SAFETY: the command line, cwd, and desktop buffers outlive every create-process call.
    // Each attempt uses this same restricted token. `CreateProcessAsUserW` needs
    // `SeIncreaseQuotaPrivilege` and returns 1314 without `SeAssignPrimaryTokenPrivilege`.
    // `CreateProcessWithTokenW` needs `SeImpersonatePrivilege` instead. Inheriting the
    // interactive desktop or standard handles can return access denied when the token
    // cannot open them, so those are dropped on a later attempt. The write restriction
    // does not depend on either handle.
    unsafe {
        enable_spawn_privileges();
        mark_stdio_inheritable();
        let pi = start_suspended(token, &mut cmdline, &cwd_wide, &mut desktop)?;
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
            TerminateProcess(pi.hProcess, 1);
            CloseHandle(pi.hThread);
            CloseHandle(pi.hProcess);
            return Err(win_err("ResumeThread"));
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
