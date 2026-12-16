use crate::{store::data_directory, wide, APP_NAME};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::mem::size_of_val;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows_sys::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS, MAX_PATH,
};
use windows_sys::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_NOEXPAND,
    RRF_RT_ANY,
};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Off,
    Left,
    Right,
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub dark: bool,
    pub hotkeys: bool,
    pub edge: Edge,
    pub auto_hide: bool,
    pub delay_ms: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            dark: false,
            hotkeys: true,
            edge: Edge::Both,
            auto_hide: true,
            delay_ms: 350,
        }
    }
}

impl Settings {
    pub fn load() -> Result<Self, String> {
        Self::load_from(&data_directory()?)
    }

    pub fn save(&self) -> Result<(), String> {
        self.save_to(&data_directory()?)
    }

    fn load_from(base: &Path) -> Result<Self, String> {
        let path = base.join(APP_NAME).join("settings.txt");
        match fs::read_to_string(&path) {
            Ok(text) => Self::decode(&text)
                .map_err(|error| format!("设置文件 {} 格式无效：{error}", path.display())),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(format!("无法读取设置文件 {}：{error}", path.display())),
        }
    }

    fn decode(text: &str) -> Result<Self, String> {
        let mut fields = HashMap::new();
        for (index, line) in text.lines().enumerate() {
            let (name, value) = line
                .split_once('=')
                .ok_or_else(|| format!("第 {} 行缺少等号", index + 1))?;
            if fields.insert(name, value).is_some() {
                return Err(format!("设置项 {name} 重复"));
            }
        }
        let mut take = |name: &str| {
            fields
                .remove(name)
                .ok_or_else(|| format!("缺少设置项 {name}"))
        };
        let settings = Self {
            dark: take("dark")?.parse().map_err(|_| "dark 无效")?,
            hotkeys: take("hotkeys")?.parse().map_err(|_| "hotkeys 无效")?,
            edge: match take("edge")? {
                "off" => Edge::Off,
                "left" => Edge::Left,
                "right" => Edge::Right,
                "both" => Edge::Both,
                _ => return Err("edge 无效".into()),
            },
            auto_hide: take("auto_hide")?.parse().map_err(|_| "auto_hide 无效")?,
            delay_ms: take("delay_ms")?.parse().map_err(|_| "delay_ms 无效")?,
        };
        if let Some(name) = fields.keys().next() {
            return Err(format!("未知设置项 {name}"));
        }
        settings.check_delay()?;
        Ok(settings)
    }

    fn check_delay(&self) -> Result<(), String> {
        match self.delay_ms {
            150 | 350 | 650 => Ok(()),
            _ => Err("delay_ms 必须为 150、350 或 650".into()),
        }
    }

    fn save_to(&self, base: &Path) -> Result<(), String> {
        self.check_delay()?;
        let directory = base.join(APP_NAME);
        fs::create_dir_all(&directory)
            .map_err(|error| format!("无法创建设置目录 {}：{error}", directory.display()))?;
        let path = directory.join("settings.txt");
        let temporary = path.with_extension("tmp");
        let edge = match self.edge {
            Edge::Off => "off",
            Edge::Left => "left",
            Edge::Right => "right",
            Edge::Both => "both",
        };
        let mut file = File::create(&temporary)
            .map_err(|error| format!("无法创建临时设置文件 {}：{error}", temporary.display()))?;
        let result = (|| -> io::Result<()> {
            writeln!(
                file,
                "dark={}\nhotkeys={}\nedge={edge}\nauto_hide={}\ndelay_ms={}",
                self.dark, self.hotkeys, self.auto_hide, self.delay_ms
            )?;
            file.sync_all()?;
            drop(file);
            crate::store::replace_file(&temporary, &path)
        })();
        if let Err(error) = result {
            let _ = fs::remove_file(&temporary);
            return Err(format!("无法保存设置文件 {}：{error}", path.display()));
        }
        Ok(())
    }
}

pub fn autostart_enabled() -> Result<bool, String> {
    Ok(read_entry(RUN_KEY, &current_command()?)? == Entry::Current)
}

pub fn set_autostart(enabled: bool) -> Result<(), String> {
    set_entry(RUN_KEY, &current_command()?, enabled)
}

fn current_command() -> Result<Vec<u16>, String> {
    let exe = std::env::current_exe().map_err(|error| format!("无法获取程序路径：{error}"))?;
    Ok(startup_command(&exe))
}

fn startup_command(exe: &Path) -> Vec<u16> {
    std::iter::once(b'"' as u16)
        .chain(exe.as_os_str().encode_wide())
        .chain("\" --startup\0".encode_utf16())
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
enum Entry {
    Missing,
    Current,
    Other,
}

fn read_entry(key: &str, command: &[u16]) -> Result<Entry, String> {
    // 只需匹配本程序的完整命令，更长的值一定属于其他启动配置。
    let mut value = vec![0u16; command.len()];
    let mut bytes = size_of_val(command) as u32;
    let mut kind = 0;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            wide(APP_NAME).as_ptr(),
            RRF_RT_ANY | RRF_NOEXPAND,
            &mut kind,
            value.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    match status {
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(Entry::Missing),
        ERROR_SUCCESS
            if kind == REG_SZ && bytes as usize == size_of_val(command) && value == command =>
        {
            Ok(Entry::Current)
        }
        ERROR_SUCCESS | ERROR_MORE_DATA => Ok(Entry::Other),
        code => Err(format!(
            "无法读取登录自启动项：{}",
            io::Error::from_raw_os_error(code as i32)
        )),
    }
}

fn set_entry(key: &str, command: &[u16], enabled: bool) -> Result<(), String> {
    let status = match (read_entry(key, command)?, enabled) {
        (Entry::Other, true) => {
            return Err(format!("登录自启动项 {APP_NAME} 已被其他启动命令占用"))
        }
        (Entry::Missing, true) => {
            if command.len() - 1 > MAX_PATH as usize {
                return Err("程序路径过长，登录自启动命令不能超过 260 个字符".into());
            }
            unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    wide(key).as_ptr(),
                    wide(APP_NAME).as_ptr(),
                    REG_SZ,
                    command.as_ptr().cast(),
                    size_of_val(command) as u32,
                )
            }
        }
        (Entry::Current, false) => unsafe {
            RegDeleteKeyValueW(
                HKEY_CURRENT_USER,
                wide(key).as_ptr(),
                wide(APP_NAME).as_ptr(),
            )
        },
        _ => return Ok(()),
    };
    if status != ERROR_SUCCESS {
        return Err(format!(
            "无法更新登录自启动项：{}",
            io::Error::from_raw_os_error(status as i32)
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Registry::RegDeleteKeyW;

    #[test]
    fn settings_round_trip_and_failed_save_preserve_the_list() {
        let root = std::env::temp_dir().join(format!("todolist-settings-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        assert_eq!(Settings::load_from(&root).unwrap(), Settings::default());
        let dir = root.join("TODOList");
        Settings::default().save_to(&root).unwrap();
        fs::write(dir.join("todos.txt"), "保留清单").unwrap();
        for (edge, delay_ms) in [
            (Edge::Off, 350),
            (Edge::Left, 150),
            (Edge::Right, 350),
            (Edge::Both, 650),
        ] {
            let settings = Settings {
                dark: true,
                hotkeys: false,
                edge,
                auto_hide: false,
                delay_ms,
            };
            settings.save_to(&root).unwrap();
            assert_eq!(Settings::load_from(&root).unwrap(), settings);
        }
        let before = Settings::load_from(&root).unwrap();
        let invalid = Settings {
            delay_ms: 0,
            ..before
        };
        assert!(invalid.save_to(&root).is_err());
        assert_eq!(Settings::load_from(&root).unwrap(), before);
        fs::create_dir(dir.join("settings.tmp")).unwrap();
        assert!(Settings::default().save_to(&root).is_err());
        assert_eq!(Settings::load_from(&root).unwrap(), before);
        assert_eq!(
            fs::read_to_string(dir.join("todos.txt")).unwrap(),
            "保留清单"
        );
        fs::write(dir.join("settings.txt"), "dark=true\n").unwrap();
        assert!(Settings::load_from(&root).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn malformed_settings_are_rejected() {
        let text = "dark=false\nhotkeys=true\nedge=both\nauto_hide=true\ndelay_ms=350\n";
        assert_eq!(Settings::decode(text).unwrap(), Settings::default());
        assert!(Settings::decode(&text.replace("both", "top")).is_err());
        assert!(Settings::decode(&text.replace("350", "0")).is_err());
        assert!(Settings::decode(&text.replace("false", "1")).is_err());
        assert!(Settings::decode(&format!("{text}edge=right\n")).is_err());
        assert!(Settings::decode(&format!("{text}unknown=true\n")).is_err());
    }

    #[test]
    fn startup_entry_only_manages_the_exact_quoted_command() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let key = format!(r"Software\TODOList-Test-{}-{stamp}", std::process::id());
        let command = startup_command(Path::new(r"C:\我的 工具\TODOList.exe"));
        assert_eq!(command, wide(r#""C:\我的 工具\TODOList.exe" --startup"#));
        assert_eq!(read_entry(&key, &command).unwrap(), Entry::Missing);
        let long_path = format!(r"C:\{}\TODOList.exe", "a".repeat(245));
        assert!(set_entry(&key, &startup_command(Path::new(&long_path)), true).is_err());
        assert_eq!(read_entry(&key, &command).unwrap(), Entry::Missing);
        set_entry(&key, &command, true).unwrap();
        set_entry(&key, &command, true).unwrap();
        assert_eq!(read_entry(&key, &command).unwrap(), Entry::Current);
        for other in [
            startup_command(Path::new(r"D:\我的 工具\TODOList.exe")),
            startup_command(Path::new(r"C:\TODOList.exe")),
            wide(r#""C:\我的 工具\TODOList.exe" --startup extra"#),
        ] {
            assert_eq!(read_entry(&key, &other).unwrap(), Entry::Other);
            assert!(set_entry(&key, &other, true).is_err());
            set_entry(&key, &other, false).unwrap();
            assert_eq!(read_entry(&key, &command).unwrap(), Entry::Current);
        }
        set_entry(&key, &command, false).unwrap();
        set_entry(&key, &command, false).unwrap();
        assert_eq!(read_entry(&key, &command).unwrap(), Entry::Missing);
        assert_eq!(
            unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, wide(&key).as_ptr()) },
            ERROR_SUCCESS
        );
    }
}
