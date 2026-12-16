use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, FILE_FLAG_DELETE_ON_CLOSE};
use windows_sys::Win32::System::ApplicationInstallationAndServicing::*;
use windows_sys::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::System::LibraryLoader::*;
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

// Windows 7 从 ole32 导出此函数，尚无 combase.dll。
#[link(name = "ole32")]
extern "system" {
    fn CoTaskMemFree(pv: *const std::ffi::c_void);
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn check(code: u32) -> Result<(), String> {
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code as i32).to_string())
    }
}

fn property(msi: MSIHANDLE, name: &str) -> Result<String, String> {
    let mut value = [0u16; 1024];
    let mut len = value.len() as u32;
    check(unsafe { MsiGetPropertyW(msi, wide(name).as_ptr(), value.as_mut_ptr(), &mut len) })?;
    String::from_utf16(&value[..len as usize]).map_err(|_| format!("安装属性 {name} 含无效字符"))
}

fn set(msi: MSIHANDLE, name: &str, value: &str) -> Result<(), String> {
    check(unsafe { MsiSetPropertyW(msi, wide(name).as_ptr(), wide(value).as_ptr()) })
}

fn saved_data(key: &str) -> Result<Option<PathBuf>, String> {
    let mut value = [0u16; MAX_PATH as usize];
    let mut bytes = std::mem::size_of_val(&value) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            wide("DataDirectory").as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            value.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if matches!(status, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) {
        return Ok(None);
    }
    check(status).map_err(|error| format!("无法读取原数据位置：{error}"))?;
    let length = value.iter().position(|&ch| ch == 0).unwrap_or(value.len());
    let path = PathBuf::from(std::ffi::OsString::from_wide(&value[..length]));
    if !path.is_absolute() || !path.ends_with("TODOList") {
        return Err(format!("原数据位置无效：{}", path.display()));
    }
    if !exists(&path)? {
        return Err(format!(
            "原数据目录 {} 不可用。请恢复原位置后重试。",
            path.display()
        ));
    }
    Ok(Some(path))
}

fn exists(path: &Path) -> Result<bool, String> {
    path.try_exists()
        .map_err(|error| format!("无法检查 {}：{error}", path.display()))
}

struct Folders {
    install: String,
    existing: Option<PathBuf>,
    sid: String,
    size: u64,
}

impl Folders {
    fn load(msi: MSIHANDLE) -> Result<Self, String> {
        let mut install = property(msi, "INSTALLDIR")?;
        let previous = property(msi, "PREVIOUSFOLDER")?;
        if install.is_empty() {
            install = if previous.is_empty() {
                property(msi, "DefaultFolder")?
            } else {
                previous.clone()
            };
        }
        let mut existing = saved_data(&property(msi, "StorageKey")?)?;
        if existing.is_none() {
            if !previous.is_empty() {
                return Err("找不到上次安装记录的数据位置。请恢复数据位置记录后重试。".into());
            }
            let base = PathBuf::from(property(msi, "LegacyBase")?);
            if !base.is_absolute() {
                return Err("无法确定当前用户的原数据目录。".into());
            }
            let old = base.join("TODOList");
            if exists(&old.join("todos.txt"))?
                || exists(&old.join("settings.txt"))?
                || exists(&base.join("MinimalTodo\\todos.txt"))?
            {
                existing = Some(old);
            }
        }
        let sid = property(msi, "UserSID")?;
        if sid.is_empty() {
            return Err("无法确定当前 Windows 用户。".into());
        }
        let size = property(msi, "ProgramBytes")?
            .parse()
            .map_err(|_| "安装包缺少程序大小")?;
        Ok(Self {
            install,
            existing,
            sid,
            size,
        })
    }

    fn data(&self) -> PathBuf {
        self.existing.clone().unwrap_or_else(|| {
            PathBuf::from(format!("{}.data", self.install.trim_end_matches('\\')))
                .join(&self.sid)
                .join("TODOList")
        })
    }

    fn validate(&self) -> Result<(), String> {
        let path = self.install.trim_end_matches('\\');
        let app = Path::new(path);
        let data = self.data();
        // 保证 MSI、Win7 和 Run 使用同一个普通本地绝对路径。
        if !app.is_absolute()
            || !path.as_bytes().get(1..3).is_some_and(|p| p == b":\\")
            || path.split('\\').skip(1).any(|part| {
                part.is_empty()
                    || part.ends_with([' ', '.'])
                    || part.contains(['<', '>', ':', '"', '/', '|', '?', '*'])
            })
        {
            return Err(format!(
                "路径“{path}”无效。请输入本地磁盘上的完整安装目录，例如 D:\\应用\\TODOList。"
            ));
        }
        if format!("\"{path}\\TODOList.exe\" --startup")
            .encode_utf16()
            .count()
            > MAX_PATH as usize
            || data.to_string_lossy().encode_utf16().count() >= MAX_PATH as usize
        {
            return Err("路径过长，请选择较短的安装目录。".into());
        }
        let lower_app = PathBuf::from(path.to_lowercase());
        let lower_data = PathBuf::from(data.to_string_lossy().to_lowercase());
        if lower_app.starts_with(&lower_data) || lower_data.starts_with(&lower_app) {
            return Err("程序与数据目录不能相互包含。请选择独立的安装目录。".into());
        }
        // 除程序本身外，为安装标记和初次保存分别预留一个 4 KiB 块。
        check_folder(app, self.size + 4096)?;
        let shared = lower_app.components().next() == lower_data.components().next();
        check_folder(&data, if shared { self.size + 8192 } else { 4096 })
    }
}

// 只在用户确认后试写。探测文件和探测创建的空目录不参与安装事务。
fn check_folder(dir: &Path, required: u64) -> Result<(), String> {
    let mut missing = Vec::new();
    for parent in dir.ancestors() {
        if exists(parent)? {
            break;
        }
        missing.push(parent);
    }
    let mut created = Vec::new();
    let result = (|| -> io::Result<()> {
        for path in missing.into_iter().rev() {
            fs::create_dir(path)?;
            created.push(path);
        }
        let mut free = 0;
        if unsafe {
            GetDiskFreeSpaceExW(
                wide(&dir.to_string_lossy()).as_ptr(),
                &mut free,
                null_mut(),
                null_mut(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        if free < required {
            return Err(io::Error::from_raw_os_error(ERROR_DISK_FULL as i32));
        }
        let probe = dir.join(format!(".todo-{}.tmp", std::process::id()));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
            .open(probe)?;
        file.write_all(&[0])?;
        file.sync_all()
    })();
    for path in created.into_iter().rev() {
        let _ = fs::remove_dir(path);
    }
    result.map_err(|error| {
        format!(
            "无法写入 {}：{error}\n请检查磁盘、剩余空间及写入权限后重试。",
            dir.display()
        )
    })
}

unsafe fn browse(hwnd: HWND) {
    let initialized = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
    let mut name = [0u16; MAX_PATH as usize];
    let title = wide("选择 TODOList 安装目录");
    let picker = BROWSEINFOW {
        hwndOwner: hwnd,
        pszDisplayName: name.as_mut_ptr(),
        lpszTitle: title.as_ptr(),
        ulFlags: BIF_RETURNONLYFSDIRS
            | BIF_EDITBOX
            | if initialized >= 0 {
                BIF_NEWDIALOGSTYLE
            } else {
                0
            },
        ..Default::default()
    };
    let result = SHBrowseForFolderW(&picker);
    if !result.is_null() {
        if SHGetPathFromIDListW(result, name.as_mut_ptr()) != 0 {
            SetDlgItemTextW(hwnd, 101, name.as_ptr());
        }
        CoTaskMemFree(result.cast());
    }
    if initialized >= 0 {
        CoUninitialize();
    }
}

unsafe extern "system" fn dialog(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> isize {
    if msg == WM_INITDIALOG {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, l as _);
        let folders = &*(l as *const Folders);
        let note = if folders.existing.is_some() {
            "已找到原有数据。继续使用上方位置，安装时不会移动文件。"
        } else {
            "清单、设置和图片保存在独立的数据目录中，卸载后保留。"
        };
        SetDlgItemTextW(hwnd, 104, wide(note).as_ptr());
        SetDlgItemTextW(hwnd, 101, wide(&folders.install).as_ptr());
        return 1;
    }
    if msg != WM_COMMAND {
        return 0;
    }
    let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Folders;
    if state.is_null() {
        return 0;
    }
    match (w & 0xffff) as i32 {
        101 if w >> 16 == EN_CHANGE as usize => {
            let length = GetWindowTextLengthW(GetDlgItem(hwnd, 101));
            let mut text = vec![0u16; (length + 1) as usize];
            let len = GetDlgItemTextW(hwnd, 101, text.as_mut_ptr(), length + 1);
            (*state).install = String::from_utf16_lossy(&text[..len as usize]);
            let data = (*state).data();
            SetDlgItemTextW(hwnd, 103, wide(&data.to_string_lossy()).as_ptr());
        }
        102 => browse(hwnd),
        IDOK => match (*state).validate() {
            Ok(()) => {
                EndDialog(hwnd, IDOK as isize);
            }
            Err(message) => {
                MessageBoxW(
                    hwnd,
                    wide(&message).as_ptr(),
                    wide("请检查安装目录").as_ptr(),
                    MB_ICONERROR,
                );
            }
        },
        IDCANCEL => {
            EndDialog(hwnd, IDCANCEL as isize);
        }
        _ => return 0,
    }
    1
}

fn choose(folders: &mut Folders) -> Result<bool, String> {
    unsafe {
        let mut module = null_mut();
        let flags =
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
        if GetModuleHandleExW(flags, dialog as *const u16, &mut module) == 0 {
            return Err(io::Error::last_os_error().to_string());
        }
        let result = DialogBoxParamW(
            module,
            1 as *const u16,
            null_mut(),
            Some(dialog),
            folders as *mut _ as isize,
        );
        if result == -1 {
            return Err(io::Error::last_os_error().to_string());
        }
        Ok(result == IDOK as isize)
    }
}

fn prepare(msi: MSIHANDLE, interactive: bool) -> Result<u32, String> {
    if !property(msi, "Installed")?.is_empty() && property(msi, "REMOVE")? == "ALL" {
        return set(msi, "INSTALLDIR", &property(msi, "PREVIOUSFOLDER")?).map(|_| ERROR_SUCCESS);
    }
    let mut folders = Folders::load(msi)?;
    if interactive {
        if !choose(&mut folders)? {
            return Ok(ERROR_INSTALL_USEREXIT);
        }
    } else {
        folders.validate()?;
    }
    set(msi, "INSTALLDIR", &folders.install)?;
    let data = folders.data();
    set(msi, "DataDirectory", &data.to_string_lossy())?;
    set(msi, "DataPathValue", &data.to_string_lossy())?;
    Ok(ERROR_SUCCESS)
}

fn run(msi: MSIHANDLE, interactive: bool) -> u32 {
    loop {
        let error = match prepare(msi, interactive) {
            Ok(code) => return code,
            Err(error) => error,
        };
        unsafe {
            if interactive {
                let result = MessageBoxW(
                    null_mut(),
                    wide(&error).as_ptr(),
                    wide("请检查原数据位置").as_ptr(),
                    MB_ICONERROR | MB_RETRYCANCEL,
                );
                if result == IDRETRY {
                    continue;
                }
                return ERROR_INSTALL_USEREXIT;
            }
            let record = MsiCreateRecord(0);
            MsiRecordSetStringW(record, 0, wide(&error).as_ptr());
            MsiProcessMessage(msi, INSTALLMESSAGE_ERROR, record);
            MsiCloseHandle(record);
            return ERROR_INSTALL_FAILURE;
        }
    }
}

#[no_mangle]
pub extern "system" fn ChooseFolders(msi: MSIHANDLE) -> u32 {
    run(msi, true)
}

#[no_mangle]
pub extern "system" fn PrepareFolders(msi: MSIHANDLE) -> u32 {
    run(msi, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_volume_and_insufficient_space_do_not_create_data() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../target/installer-lab/test-{}",
            std::process::id()
        ));
        assert!(!dir.exists());
        let message = check_folder(&dir.join("数据"), u64::MAX).unwrap_err();
        assert!(message.contains(&ERROR_DISK_FULL.to_string()));
        assert!(!dir.exists());

        let drives = unsafe { windows_sys::Win32::Storage::FileSystem::GetLogicalDrives() };
        let letter = (b'D'..=b'Z')
            .rev()
            .find(|&letter| drives & (1 << (letter - b'A')) == 0)
            .expect("需要一个未挂载的盘符");
        let missing = PathBuf::from(format!(
            "{}:\\TODOListLab-{}",
            char::from(letter),
            std::process::id()
        ));
        assert!(check_folder(&missing, 4096).is_err());
    }
}
