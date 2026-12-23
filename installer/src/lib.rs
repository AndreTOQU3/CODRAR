//! O que o instalador e o desinstalador têm em comum: pasta, atalhos, registro e caixas de diálogo.
#![cfg(windows)]
use std::path::{Path, PathBuf};
use std::{env, io};
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile, STGM_READ};
use windows::Win32::UI::Controls::{
    TASKDIALOG_BUTTON, TASKDIALOG_COMMON_BUTTON_FLAGS, TASKDIALOGCONFIG, TASKDIALOGCONFIG_0, TDF_ALLOW_DIALOG_CANCELLATION, TDF_VERIFICATION_FLAG_CHECKED,
    TaskDialogIndirect,
};
use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Programs, IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::IDCANCEL;
use windows::core::{BOOL, GUID, HSTRING, Interface, PCWSTR};
use winreg::{RegKey, enums::HKEY_CURRENT_USER};

pub const EXE: &str = "CODRAR.exe";
pub const UNINSTALLER: &str = "Desinstalar.exe";
const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\CODRAR";

/// Escolhe o texto: português num Windows em português do Brasil, inglês nos demais.
pub fn tr<'a>(pt: &'a str, en: &'a str) -> &'a str {
    if unsafe { GetUserDefaultUILanguage() } == 0x0416 { pt } else { en }
}

pub fn folder() -> io::Result<PathBuf> {
    let local = env::var_os("LOCALAPPDATA").ok_or(io::ErrorKind::NotFound)?;
    Ok(PathBuf::from(local).join("Programs").join("CODRAR"))
}

fn known(id: &GUID) -> io::Result<PathBuf> {
    unsafe {
        let text = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None)?;
        let path = text.to_string().map_err(io::Error::other);
        CoTaskMemFree(Some(text.0 as _));
        Ok(path?.into())
    }
}

/// Atalhos do Menu Iniciar e da área de trabalho.
pub fn shortcuts() -> io::Result<[PathBuf; 2]> {
    Ok([known(&FOLDERID_Programs)?.join("CODRAR.lnk"), known(&FOLDERID_Desktop)?.join("CODRAR.lnk")])
}

pub fn make_shortcut(link: &Path, exe: &Path) -> io::Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        shell.SetPath(&HSTRING::from(exe))?;
        if let Some(dir) = exe.parent() {
            shell.SetWorkingDirectory(&HSTRING::from(dir))?;
        }
        shell.cast::<IPersistFile>()?.Save(&HSTRING::from(link), true)?;
    }
    Ok(())
}

/// O atalho leva ao executável instalado? Um atalho de outra cópia fica onde está.
pub fn is_ours(link: &Path, exe: &Path) -> bool {
    let target = || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        shell.cast::<IPersistFile>()?.Load(&HSTRING::from(link), STGM_READ)?;
        let mut path = [0u16; 1024];
        shell.GetPath(&mut path, std::ptr::null_mut(), 0)?;
        let end = path.iter().position(|c| *c == 0).unwrap_or(path.len());
        windows::core::Result::Ok(String::from_utf16_lossy(&path[..end]))
    };
    target().is_ok_and(|t| t.to_lowercase() == exe.to_string_lossy().to_lowercase())
}

/// Põe o programa na lista de aplicativos instalados do Windows.
pub fn register(dir: &Path, bytes: u64) -> io::Result<()> {
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(KEY)?;
    let uninstaller = dir.join(UNINSTALLER);
    key.set_value("DisplayName", &"CODRAR")?;
    key.set_value("DisplayVersion", &env!("CARGO_PKG_VERSION"))?;
    key.set_value("Publisher", &"AndreTOQU3")?;
    key.set_value("DisplayIcon", &dir.join(EXE).display().to_string())?;
    key.set_value("InstallLocation", &dir.display().to_string())?;
    key.set_value("UninstallString", &format!("\"{}\"", uninstaller.display()))?;
    key.set_value("QuietUninstallString", &format!("\"{}\" --silencioso", uninstaller.display()))?;
    key.set_value("EstimatedSize", &((bytes / 1024) as u32))?;
    key.set_value("NoModify", &1u32)?;
    key.set_value("NoRepair", &1u32)
}

pub fn unregister() -> io::Result<()> {
    match RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(KEY) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Uma caixa do Windows. Devolve o botão apertado, contando de 0, e se a caixinha ficou marcada.
pub fn dialog(title: &str, text: &str, buttons: &[&str], check: Option<&str>) -> (Option<usize>, bool) {
    let labels: Vec<HSTRING> = buttons.iter().map(|b| HSTRING::from(*b)).collect();
    let list: Vec<TASKDIALOG_BUTTON> =
        labels.iter().enumerate().map(|(i, l)| TASKDIALOG_BUTTON { nButtonID: 100 + i as i32, pszButtonText: PCWSTR(l.as_ptr()) }).collect();
    let [window, title, text, check_text] = ["CODRAR", title, text, check.unwrap_or_default()].map(HSTRING::from);
    let config = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        hInstance: unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(None) }.unwrap_or_default().into(),
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_VERIFICATION_FLAG_CHECKED,
        dwCommonButtons: TASKDIALOG_COMMON_BUTTON_FLAGS(0),
        pszWindowTitle: PCWSTR(window.as_ptr()),
        // O ícone do programa, que o winresource grava com o número 1.
        Anonymous1: TASKDIALOGCONFIG_0 { pszMainIcon: PCWSTR(1 as _) },
        pszMainInstruction: PCWSTR(title.as_ptr()),
        pszContent: PCWSTR(text.as_ptr()),
        cButtons: list.len() as u32,
        pButtons: list.as_ptr(),
        pszVerificationText: if check.is_some() { PCWSTR(check_text.as_ptr()) } else { PCWSTR::null() },
        ..Default::default()
    };
    let (mut pressed, mut checked) = (IDCANCEL.0, BOOL(0));
    let shown = unsafe { TaskDialogIndirect(&config, Some(&mut pressed), None, Some(&mut checked)) };
    let button = usize::try_from(pressed - 100).ok().filter(|b| shown.is_ok() && *b < buttons.len());
    (button, check.is_some() && checked.as_bool())
}
