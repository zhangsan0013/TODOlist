use std::fs;
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{ERROR_SUCCESS, MAX_PATH};
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};

pub fn data_directory() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|error| format!("无法获取程序路径：{error}"))?;
    if let Some(base) = installed_directory(&exe)? {
        return Ok(base);
    }
    std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("APPDATA"))
        .map(PathBuf::from)
        .ok_or_else(|| "系统没有提供 LOCALAPPDATA 或 APPDATA 目录".to_owned())
}

fn installed_directory(exe: &Path) -> Result<Option<PathBuf>, String> {
    if !exe
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("TODOList.exe"))
    {
        return Ok(None);
    }
    // 安装标记随程序卸载。数据位置由当前用户保留，供换盘升级和重装使用。
    let marker = exe.with_file_name("TODOList.install");
    let text = match fs::read_to_string(&marker) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("无法读取安装标记 {}：{error}", marker.display())),
    };
    let key = text
        .lines()
        .find_map(|line| line.strip_prefix("StorageKey="))
        .filter(|key| !key.is_empty() && !key.contains('\0'))
        .ok_or_else(|| format!("安装标记 {} 无效，请修复安装。", marker.display()))?;
    let mut value = [0u16; MAX_PATH as usize];
    let mut bytes = std::mem::size_of_val(&value) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            crate::wide(key).as_ptr(),
            crate::wide("DataDirectory").as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            value.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if status != ERROR_SUCCESS {
        let error = io::Error::from_raw_os_error(status as i32);
        return Err(format!(
            "无法读取安装时记录的数据位置：{error}。请修复安装。"
        ));
    }
    let length = value.iter().position(|&ch| ch == 0).unwrap_or(value.len());
    let path = PathBuf::from(std::ffi::OsString::from_wide(&value[..length]));
    if !path.is_absolute() || path.file_name().is_none() || !path.ends_with("TODOList") {
        return Err(format!("安装时记录的数据位置无效：{}", path.display()));
    }
    let meta = fs::metadata(&path).map_err(|error| {
        format!(
            "无法访问数据目录 {}：{error}。请恢复原目录后重试。",
            path.display()
        )
    })?;
    if !meta.is_dir() {
        return Err(format!("数据位置不是目录：{}", path.display()));
    }
    Ok(path.parent().map(Path::to_path_buf))
}
