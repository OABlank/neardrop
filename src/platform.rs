//! Explorer integration, toasts, and folder dialogs. Windows-only pieces no-op elsewhere
//! so the same UI code typechecks on the Linux test host.

use std::path::{Path, PathBuf};
use std::process::Command;

/// `CREATE_NO_WINDOW`. A GUI-subsystem exe that spawns `powershell.exe` or
/// `netsh.exe` otherwise allocates a visible console for each child.
#[cfg_attr(not(windows), allow(dead_code))]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg_attr(not(windows), allow(dead_code))]
fn no_window(program: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut cmd = Command::new(program);
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd
    }
    #[cfg(not(windows))]
    {
        let _ = CREATE_NO_WINDOW;
        Command::new(program)
    }
}

/// True when an existing shortcut already points at this exe with these arguments.
#[cfg_attr(not(windows), allow(dead_code))]
fn shortcut_current(
    have_target: &str,
    have_args: &str,
    want_target: &str,
    want_args: &str,
) -> bool {
    fn norm(path: &str) -> String {
        path.trim()
            .trim_matches('"')
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_ascii_lowercase()
    }
    !want_target.is_empty()
        && norm(have_target) == norm(want_target)
        && have_args.trim() == want_args.trim()
}

pub fn open_folder(path: &Path) {
    #[cfg(windows)]
    {
        let _ = no_window("explorer").arg(path).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg(path).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = Command::new("xdg-open").arg(path).spawn();
    }
}

pub fn pick_folder() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        return windows_imp::pick_folder();
    }
    #[cfg(not(windows))]
    {
        None
    }
}

pub fn register_shell(exe: &Path, label: &str) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        windows_imp::register_shell(exe, label)
    }
    #[cfg(not(windows))]
    {
        let _ = (exe, label);
        Ok(())
    }
}

pub fn unregister_shell() -> std::io::Result<()> {
    #[cfg(windows)]
    {
        windows_imp::unregister_shell()
    }
    #[cfg(not(windows))]
    {
        Ok(())
    }
}

pub fn set_startup(enable: bool, exe: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        windows_imp::set_startup(enable, exe)
    }
    #[cfg(not(windows))]
    {
        let _ = (enable, exe);
        Ok(())
    }
}

pub fn show_toast(title: &str, body: &str, action: &str) {
    #[cfg(windows)]
    {
        windows_imp::show_toast(title, body, action);
    }
    #[cfg(not(windows))]
    {
        tracing::info!(title, body, action, "toast");
    }
}

pub fn elevate_firewall(exe: &Path) {
    #[cfg(windows)]
    {
        windows_imp::elevate_firewall(exe);
    }
    #[cfg(not(windows))]
    {
        let _ = exe;
    }
}

pub fn install_firewall_rule(exe: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        windows_imp::install_firewall_rule(exe)
    }
    #[cfg(not(windows))]
    {
        let _ = exe;
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "firewall rules are configured on Windows",
        ))
    }
}

#[cfg(windows)]
mod windows_imp {
    use std::path::{Path, PathBuf};

    use winreg::enums::*;
    use winreg::RegKey;

    use crate::util::xml_escape;

    const AUMID: &str = "NearDrop.Desktop";
    const POWERSHELL_AUMID: &str =
        r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe";

    pub fn register_shell(exe: &Path, label: &str) -> std::io::Result<()> {
        let exe_s = exe.display().to_string();
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let (key, _) =
            hkcu.create_subkey(r"Software\Classes\AllFilesystemObjects\shell\NearDrop")?;
        key.set_value("MUIVerb", &label)?;
        key.set_value("Icon", &format!("\"{exe_s}\",0"))?;
        key.set_value("MultiSelectModel", &"Player")?;
        let (cmd, _) = key.create_subkey("command")?;
        cmd.set_value("", &format!("\"{exe_s}\" --send \"%1\""))?;

        register_protocol(&hkcu, &exe_s)?;
        write_sendto_shortcut(exe, label)?;
        write_start_menu_shortcut(exe)?;
        Ok(())
    }

    pub fn unregister_shell() -> std::io::Result<()> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let _ = hkcu.delete_subkey_all(r"Software\Classes\AllFilesystemObjects\shell\NearDrop");
        let _ = hkcu.delete_subkey_all(r"Software\Classes\neardrop");
        if let Some(sendto) = sendto_dir() {
            for name in ["Отправить на iPhone.lnk", "Send to iPhone.lnk"] {
                let _ = std::fs::remove_file(sendto.join(name));
            }
        }
        Ok(())
    }

    pub fn set_startup(enable: bool, exe: &Path) -> std::io::Result<()> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let (run, _) = hkcu.create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run")?;
        if enable {
            run.set_value("NearDrop", &format!("\"{}\"", exe.display()))?;
        } else {
            let _ = run.delete_value("NearDrop");
        }
        Ok(())
    }

    fn register_protocol(hkcu: &RegKey, exe: &str) -> std::io::Result<()> {
        let (key, _) = hkcu.create_subkey(r"Software\Classes\neardrop")?;
        key.set_value("", &"URL:NearDrop Protocol")?;
        key.set_value("URL Protocol", &"")?;
        let (cmd, _) = key.create_subkey(r"shell\open\command")?;
        cmd.set_value("", &format!("\"{exe}\" \"%1\""))?;
        Ok(())
    }

    pub fn show_toast(title: &str, body: &str, action: &str) {
        let xml = format!(
            r#"<toast activationType="protocol" launch="neardrop://open-inbox"><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual><actions><action content="{}" arguments="neardrop://open-inbox" activationType="protocol"/></actions></toast>"#,
            xml_escape(title),
            xml_escape(body),
            xml_escape(action)
        );
        if toast_with(&xml, AUMID).is_err() {
            let _ = toast_with(&xml, POWERSHELL_AUMID);
        }
    }

    fn toast_with(xml: &str, aumid: &str) -> windows::core::Result<()> {
        use windows::core::HSTRING;
        use windows::Data::Xml::Dom::XmlDocument;
        use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};

        let doc = XmlDocument::new()?;
        doc.LoadXml(&HSTRING::from(xml))?;
        let toast = ToastNotification::CreateToastNotification(&doc)?;
        let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(aumid))?;
        notifier.Show(&toast)?;
        Ok(())
    }

    pub fn elevate_firewall(exe: &Path) {
        use windows::core::PCWSTR;
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let op = wide("runas");
        let file = wide(&exe.display().to_string());
        let args = wide("--install-firewall");
        unsafe {
            ShellExecuteW(
                None,
                PCWSTR(op.as_ptr()),
                PCWSTR(file.as_ptr()),
                PCWSTR(args.as_ptr()),
                None,
                SW_SHOWNORMAL,
            );
        }
    }

    pub fn install_firewall_rule(exe: &Path) -> std::io::Result<()> {
        let program = format!("program={}", exe.display());
        let _ = super::no_window("netsh")
            .args(["advfirewall", "firewall", "delete", "rule", "name=NearDrop"])
            .status();
        let status = super::no_window("netsh")
            .args([
                "advfirewall",
                "firewall",
                "add",
                "rule",
                "name=NearDrop",
                "dir=in",
                "action=allow",
                &program,
                "enable=yes",
                "profile=private",
            ])
            .status()?;
        if status.success() {
            Ok(())
        } else {
            Err(std::io::Error::other(
                "netsh could not add the firewall rule",
            ))
        }
    }

    pub fn pick_folder() -> Option<PathBuf> {
        let script = r#"
Add-Type -AssemblyName System.Windows.Forms
$d = New-Object System.Windows.Forms.FolderBrowserDialog
if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { Write-Output $d.SelectedPath }
"#;
        let out = super::no_window("powershell")
            .args(["-NoProfile", "-STA", "-Command", script])
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if text.is_empty() {
            None
        } else {
            Some(PathBuf::from(text))
        }
    }

    fn write_sendto_shortcut(exe: &Path, label: &str) -> std::io::Result<()> {
        let Some(dir) = sendto_dir() else {
            return Ok(());
        };
        std::fs::create_dir_all(&dir)?;
        let file_name = if label.contains("Отправить") {
            "Отправить на iPhone.lnk"
        } else {
            "Send to iPhone.lnk"
        };
        // Drop the other language's shortcut. Deleting a file does not open a console.
        for name in ["Отправить на iPhone.lnk", "Send to iPhone.lnk"] {
            if name != file_name {
                let _ = std::fs::remove_file(dir.join(name));
            }
        }
        ensure_shortcut(exe, &dir.join(file_name), "--send", label)
    }

    fn write_start_menu_shortcut(exe: &Path) -> std::io::Result<()> {
        let Some(base) = dirs::data_dir() else {
            return Ok(());
        };
        let dir = base.join(r"Microsoft\Windows\Start Menu\Programs");
        std::fs::create_dir_all(&dir)?;
        ensure_shortcut(exe, &dir.join("NearDrop.lnk"), "", "NearDrop")
    }

    /// Write the shortcut only when the existing one points somewhere else.
    fn ensure_shortcut(exe: &Path, lnk: &Path, args: &str, desc: &str) -> std::io::Result<()> {
        let target = exe.display().to_string();
        if let Some((have_target, have_args)) = read_shortcut(lnk) {
            if super::shortcut_current(&have_target, &have_args, &target, args) {
                return Ok(());
            }
        }
        write_shortcut(exe, lnk, args, desc)
    }

    fn read_shortcut(lnk: &Path) -> Option<(String, String)> {
        if !lnk.exists() {
            return None;
        }
        unsafe { read_shortcut_com(lnk).ok() }
    }

    unsafe fn read_shortcut_com(lnk: &Path) -> windows::core::Result<(String, String)> {
        use windows::core::{Interface, PCWSTR};
        use windows::Win32::System::Com::{
            CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ,
        };
        use windows::Win32::UI::Shell::IShellLinkW;

        ensure_com();
        let link: IShellLinkW = CoCreateInstance(shell_link_clsid(), None, CLSCTX_INPROC_SERVER)?;
        let persist: IPersistFile = link.cast()?;
        let path = wide(&lnk.display().to_string());
        persist.Load(PCWSTR(path.as_ptr()), STGM_READ)?;
        let mut target = [0u16; 1024];
        // 0x4 is SLGP_RAWPATH: the path stored in the shortcut, not a resolved 8.3 name.
        link.GetPath(&mut target, std::ptr::null_mut(), 0x4)?;
        let mut args = [0u16; 1024];
        link.GetArguments(&mut args)?;
        Ok((utf16_buf(&target), utf16_buf(&args)))
    }

    fn write_shortcut(exe: &Path, lnk: &Path, args: &str, desc: &str) -> std::io::Result<()> {
        unsafe { write_shortcut_com(exe, lnk, args, desc) }
            .map_err(|err| std::io::Error::other(err.to_string()))
    }

    unsafe fn write_shortcut_com(
        exe: &Path,
        lnk: &Path,
        args: &str,
        desc: &str,
    ) -> windows::core::Result<()> {
        use windows::core::{Interface, PCWSTR};
        use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER};
        use windows::Win32::UI::Shell::IShellLinkW;

        ensure_com();
        let link: IShellLinkW = CoCreateInstance(shell_link_clsid(), None, CLSCTX_INPROC_SERVER)?;
        let target = wide(&exe.display().to_string());
        let arguments = wide(args);
        let description = wide(desc);
        let workdir = wide(&exe.parent().unwrap_or(Path::new(".")).display().to_string());
        let file = wide(&lnk.display().to_string());
        link.SetPath(PCWSTR(target.as_ptr()))?;
        link.SetArguments(PCWSTR(arguments.as_ptr()))?;
        link.SetDescription(PCWSTR(description.as_ptr()))?;
        link.SetWorkingDirectory(PCWSTR(workdir.as_ptr()))?;
        link.SetIconLocation(PCWSTR(target.as_ptr()), 0)?;
        let persist: IPersistFile = link.cast()?;
        persist.Save(PCWSTR(file.as_ptr()), true)?;
        Ok(())
    }

    fn ensure_com() {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
    }

    fn shell_link_clsid() -> *const windows::core::GUID {
        // CLSID_ShellLink {00021401-0000-0000-C000-000000000046}
        static CLSID: std::sync::OnceLock<windows::core::GUID> = std::sync::OnceLock::new();
        CLSID
            .get_or_init(|| windows::core::GUID::from_u128(0x0002_1401_0000_0000_c000_000000000046))
            as *const windows::core::GUID
    }

    fn sendto_dir() -> Option<PathBuf> {
        dirs::data_dir().map(|p| p.join(r"Microsoft\Windows\SendTo"))
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn utf16_buf(buf: &[u16]) -> String {
        let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    }
}

#[cfg(test)]
mod tests {
    use super::shortcut_current;

    #[test]
    fn shortcut_skip_ignores_case_and_slashes() {
        assert!(shortcut_current(
            r"C:\Apps\NearDrop.exe",
            "--send",
            r"c:/apps/NearDrop.exe",
            "--send",
        ));
        assert!(!shortcut_current(
            r"C:\Old\NearDrop.exe",
            "--send",
            r"C:\Apps\NearDrop.exe",
            "--send",
        ));
        assert!(!shortcut_current(
            r"C:\Apps\NearDrop.exe",
            "",
            r"C:\Apps\NearDrop.exe",
            "--send",
        ));
    }
}
