use super::*;
use crate::image::{decode, Bitmap};
use std::collections::VecDeque;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver},
    Arc,
};
use windows_sys::Win32::UI::Controls::Dialogs::*;

const ADD: i32 = 450;
const REMOVE: i32 = 451;
const PREVIOUS: i32 = 452;
const NEXT: i32 = 453;
const READY: u32 = WM_APP + 45;
const CACHE_LIMIT: usize = 8 * 1024 * 1024;

#[derive(Default)]
struct Cache(VecDeque<(String, Bitmap)>);

impl Cache {
    fn select(&mut self, id: &str) -> bool {
        if let Some(i) = self.0.iter().position(|(key, _)| key == id) {
            let hit = self.0.remove(i).unwrap();
            self.0.push_front(hit);
            return true;
        }
        false
    }

    fn put(&mut self, id: String, image: Bitmap) {
        self.0.push_front((id, image));
        let mut used = 0;
        self.0.retain(|(_, bitmap)| {
            used += bitmap.pixels.len() * 4;
            used <= CACHE_LIMIT
        });
    }
}

struct Loaded {
    additions: Vec<ImageRef>,
    bitmap: Bitmap,
}
struct Job {
    rx: Receiver<Result<Loaded, String>>,
    cancelled: Arc<AtomicBool>,
}

pub(super) struct Gallery {
    ui: Dialog,
    files: ImageFiles,
    pub items: Vec<ImageRef>,
    index: usize,
    editable: bool,
    cache: Cache,
    job: Option<Job>,
    status: String,
}

impl Gallery {
    pub(super) fn new(ui: Dialog, files: ImageFiles, items: Vec<ImageRef>, editable: bool) -> Self {
        Self {
            ui,
            files,
            items,
            index: 0,
            editable,
            cache: Cache::default(),
            job: None,
            status: String::new(),
        }
    }

    unsafe fn setup(&mut self, hwnd: HWND) -> Result<(), String> {
        let ui = &mut self.ui;
        ui.setup(
            hwnd,
            if self.editable {
                "管理图片"
            } else {
                "图片预览"
            },
            720,
            514,
        );
        let r = client_rect(hwnd);
        let y = (r.bottom * 96 / ui.dpi) - 50;
        let right = (r.right * 96 / ui.dpi) - 16;
        ui.button("上一张", PREVIOUS, [16, y, 74, 32])?;
        ui.button("下一张", NEXT, [96, y, 74, 32])?;
        if self.editable {
            ui.button("添加图片", ADD, [right - 348, y, 92, 32])?;
            ui.button("移除", REMOVE, [right - 248, y, 70, 32])?;
            ui.button("取消", IDCANCEL, [right - 162, y, 76, 32])?;
        }
        ui.button(
            if self.editable { "完成" } else { "关闭" },
            IDOK,
            [right - 78, y, 78, 32],
        )?;
        self.refresh();
        Ok(())
    }

    unsafe fn area(&self) -> RECT {
        let r = client_rect(self.ui.hwnd);
        layout::rect(
            self.ui.px(16),
            self.ui.px(14),
            r.right - self.ui.px(16),
            r.bottom - self.ui.px(94),
        )
    }

    unsafe fn refresh(&self) {
        let hwnd = self.ui.hwnd;
        let ready = self.job.is_none();
        for (id, enabled) in [
            (ADD, true),
            (REMOVE, !self.items.is_empty()),
            (PREVIOUS, self.index > 0),
            (NEXT, self.index + 1 < self.items.len()),
            (IDOK, true),
        ] {
            let control = GetDlgItem(hwnd, id);
            if !control.is_null() {
                EnableWindow(control, i32::from(ready && enabled));
            }
        }
        InvalidateRect(hwnd, null(), 0);
    }

    unsafe fn load(&mut self, paths: Vec<PathBuf>) {
        let current = self.items.get(self.index).cloned();
        self.status.clear();
        if paths.is_empty()
            && current
                .as_ref()
                .map_or(true, |img| self.cache.select(img.id()))
        {
            self.refresh();
            return;
        }
        let area = self.area();
        // 固定尺寸预览最多占 1280×900×4 字节。只在当前对话框内复用同尺寸图片。
        let w = (area.right - area.left).clamp(1, 1280) as u32;
        let h = (area.bottom - area.top).clamp(1, 900) as u32;
        let files = self.files.clone();
        let (tx, rx) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        let target = self.ui.hwnd as usize;
        let result = std::thread::Builder::new()
            .name("image".into())
            .spawn(move || {
                // 快速关闭再打开预览时，上一张的 WIC 调用可能尚未返回。
                static DECODING: std::sync::Mutex<()> = std::sync::Mutex::new(());
                let _decoder = DECODING.lock().unwrap();
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let load = || -> Result<Loaded, String> {
                    let mut additions = Vec::new();
                    let mut bitmap = None;
                    for path in paths {
                        if stop.load(Ordering::Relaxed) {
                            return Err("已取消导入".into());
                        }
                        let item = files.import(&path)?;
                        if stop.load(Ordering::Relaxed) {
                            return Err("已取消导入".into());
                        }
                        // 校验实际导入的副本。任一文件损坏时整个选择批次随草稿释放。
                        drop(bitmap.take());
                        let image = decode(item.path(), w, h).map_err(|e| {
                            format!(
                                "未导入 {}，{e}",
                                path.file_name().unwrap_or_default().to_string_lossy()
                            )
                        })?;
                        bitmap = Some(image);
                        additions.push(item);
                    }
                    let bitmap = match bitmap {
                        Some(value) => value,
                        None => decode(current.as_ref().unwrap().path(), w, h)?,
                    };
                    Ok(Loaded { additions, bitmap })
                };
                if tx.send(load()).is_ok() {
                    PostMessageW(target as HWND, READY, 0, 0);
                }
            });
        match result {
            Ok(_) => self.job = Some(Job { rx, cancelled }),
            Err(e) => self.status = format!("无法启动图片加载：{e}"),
        }
        self.refresh();
    }

    unsafe fn finish(&mut self) {
        let Some(job) = self.job.as_ref() else {
            return;
        };
        let Ok(result) = job.rx.try_recv() else {
            return;
        };
        self.job = None;
        match result {
            Ok(Loaded { additions, bitmap }) => {
                if !additions.is_empty() {
                    self.items.extend(additions);
                    self.index = self.items.len() - 1;
                }
                self.cache
                    .put(self.items[self.index].id().to_owned(), bitmap);
            }
            Err(error) => self.status = error,
        }
        self.refresh();
    }

    unsafe fn command(&mut self, id: i32) {
        let hwnd = self.ui.hwnd;
        if id == IDCANCEL {
            if let Some(job) = self.job.take() {
                job.cancelled.store(true, Ordering::Relaxed);
            }
            EndDialog(hwnd, IDCANCEL as isize);
            return;
        }
        if self.job.is_some() {
            return;
        }
        match id {
            IDOK => {
                EndDialog(hwnd, IDOK as isize);
            }
            PREVIOUS if self.index > 0 => {
                self.index -= 1;
                self.load(Vec::new());
            }
            NEXT if self.index + 1 < self.items.len() => {
                self.index += 1;
                self.load(Vec::new());
            }
            REMOVE if self.editable && !self.items.is_empty() => {
                let item = self.items.remove(self.index);
                self.cache.0.retain(|(id, _)| id != item.id());
                self.index = self.index.min(self.items.len().saturating_sub(1));
                self.load(Vec::new());
            }
            ADD if self.editable => match select_files(hwnd) {
                Ok(paths) if !paths.is_empty() => self.load(paths),
                Ok(_) => {}
                Err(e) => message_box(hwnd, &e, APP_NAME, MB_ICONERROR | MB_OK),
            },
            _ => {}
        }
    }

    unsafe fn paint(&self) {
        let hwnd = self.ui.hwnd;
        let mut ps = zeroed();
        let dc = BeginPaint(hwnd, &mut ps);
        if dc.is_null() {
            return;
        }
        let area = self.area();
        let ui = &self.ui;
        let theme = ui.theme;
        FillRect(dc, &client_rect(hwnd), ui.brush);
        let bg = CreateSolidBrush(theme.bg_top.colorref());
        FillRect(dc, &area, bg);
        DeleteObject(bg);
        let current = self.items.get(self.index);
        let loaded = self
            .cache
            .0
            .front()
            .filter(|(key, _)| current.is_some_and(|item| item.id() == key));
        let hint = if self.job.is_some() {
            "正在加载图片…"
        } else if !self.status.is_empty() && loaded.is_none() {
            &self.status
        } else if let Some((_, image)) = loaded {
            let mut info = BITMAPINFO::default();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = image.width;
            info.bmiHeader.biHeight = -image.height;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            info.bmiHeader.biCompression = BI_RGB;
            StretchDIBits(
                dc,
                (area.right + area.left - image.width) / 2,
                (area.bottom + area.top - image.height) / 2,
                image.width,
                image.height,
                0,
                0,
                image.width,
                image.height,
                image.pixels.as_ptr().cast(),
                &info,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
            ""
        } else {
            "点击「添加图片」选择本地图片，可一次选择多张"
        };
        let old = SelectObject(dc, ui.font);
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(
            dc,
            if self.status.is_empty() {
                theme.text_secondary
            } else {
                theme.danger
            }
            .colorref(),
        );
        if !hint.is_empty() {
            let mut r = RECT {
                left: area.left + ui.px(16),
                right: area.right - ui.px(16),
                ..area
            };
            DrawTextW(
                dc,
                wide(hint).as_ptr(),
                -1,
                &mut r,
                DT_CENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_VCENTER | DT_NOPREFIX,
            );
        }
        let keep_previous = loaded.is_some() && !self.status.is_empty();
        let count = if keep_previous {
            format!("{}。已保留原图片", self.status)
        } else if self.items.is_empty() {
            "尚未添加图片".to_owned()
        } else {
            format!("第 {} 张，共 {} 张", self.index + 1, self.items.len())
        };
        let mut footer = RECT {
            top: area.bottom,
            bottom: area.bottom + ui.px(38),
            ..area
        };
        SetTextColor(
            dc,
            if keep_previous {
                theme.danger
            } else {
                theme.text_secondary
            }
            .colorref(),
        );
        DrawTextW(
            dc,
            wide(&count).as_ptr(),
            -1,
            &mut footer,
            DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        SelectObject(dc, old);
        EndPaint(hwnd, &ps);
    }
}

unsafe fn select_files(hwnd: HWND) -> Result<Vec<PathBuf>, String> {
    let mut buffer = vec![0u16; 32768];
    let filter = wide("图片文件\0*.jpg;*.jpeg;*.png;*.bmp;*.gif;*.tif;*.tiff\0\0");
    let mut ofn = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: filter.as_ptr(),
        lpstrFile: buffer.as_mut_ptr(),
        nMaxFile: buffer.len() as u32,
        Flags: OFN_EXPLORER
            | OFN_ALLOWMULTISELECT
            | OFN_FILEMUSTEXIST
            | OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if GetOpenFileNameW(&mut ofn) == 0 {
        let error = CommDlgExtendedError();
        if error == 0 {
            return Ok(Vec::new());
        }
        return Err(format!("无法选取图片（0x{error:X}）"));
    }
    let mut parts = buffer
        .split(|c| *c == 0)
        .take_while(|p| !p.is_empty())
        .map(OsString::from_wide);
    let first = PathBuf::from(parts.next().unwrap());
    let paths = parts.map(|name| first.join(name)).collect::<Vec<_>>();
    Ok(if paths.is_empty() { vec![first] } else { paths })
}

pub(super) unsafe extern "system" fn handle(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if msg == WM_INITDIALOG {
        let gallery = &mut *(lp as *mut Gallery);
        if let Err(e) = gallery.setup(hwnd) {
            message_box(hwnd, &e, APP_NAME, MB_OK | MB_ICONERROR);
            EndDialog(hwnd, IDCANCEL as isize);
            return 1;
        }
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, lp as _);
        if !gallery.items.is_empty() {
            gallery.load(Vec::new());
        }
        return 1;
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Gallery;
    if ptr.is_null() {
        return 0;
    }
    match msg {
        WM_DRAWITEM => return (*ptr).ui.draw_button(&*(lp as *const DRAWITEMSTRUCT)),
        WM_PAINT => (*ptr).paint(),
        WM_ERASEBKGND => {}
        WM_COMMAND => (*ptr).command((wp & 0xffff) as i32),
        WM_CLOSE => (*ptr).command(IDCANCEL),
        READY => (*ptr).finish(),
        _ => return 0,
    }
    1
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_evicts_by_decoded_bytes() {
        let mut cache = Cache::default();
        for id in ["a", "b", "c"] {
            if id == "c" {
                assert!(cache.select("a"));
            }
            cache.put(
                id.into(),
                Bitmap {
                    width: 1024,
                    height: 1024,
                    pixels: vec![0; 1024 * 1024],
                },
            );
        }
        assert!(cache.select("a"));
        assert!(!cache.select("b"));
        assert!(cache.select("c"));
    }
}
