use std::ffi::c_void;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::ptr::{null, null_mut};
use windows_sys::core::{IUnknown_Vtbl, GUID, HRESULT};

/// 首行在上，像素为 GDI 32 位 BI_RGB 使用的 0x00RRGGBB。
pub struct Bitmap {
    pub width: i32,
    pub height: i32,
    pub pixels: Vec<u32>,
}

/// 在工作线程上读取首帧。返回时已释放源文件和所有 COM 接口。
pub fn decode(path: &Path, max_width: u32, max_height: u32) -> Result<Bitmap, String> {
    if max_width == 0 || max_height == 0 {
        return Err("预览尺寸不能为空".into());
    }
    let file = open_image(path).map_err(|error| format!("打开图片失败：{error}"))?;
    unsafe {
        check(CoInitializeEx(null(), 0), "初始化 COM")?;
        let _apartment = Apartment;
        let factory = Com::<Factory>::create("创建 WIC 工厂", |out| {
            CoCreateInstance(&CLSID_FACTORY, null_mut(), 1, &IID_FACTORY, out)
        })?;
        let decoder = Com::<Decoder>::create("打开图片", |out| {
            (factory.table().create_decoder)(
                factory.ptr(),
                file.as_raw_handle() as usize,
                null(),
                0,
                out,
            )
        })?;
        let frame = Com::<Source>::create("读取图片首帧", |out| {
            (decoder.table().get_frame)(decoder.ptr(), 0, out)
        })?;
        let (mut w, mut h) = (0, 0);
        check(
            (frame.table().get_size)(frame.ptr(), &mut w, &mut h),
            "读取图片尺寸",
        )?;
        let (width, height) = fit(w, h, max_width, max_height)?;
        let scaler;
        let source = if (width, height) == (w, h) {
            frame.ptr()
        } else {
            scaler = Com::<Scaler>::create("创建图片缩放器", |out| {
                (factory.table().create_scaler)(factory.ptr(), out)
            })?;
            check(
                (scaler.table().initialize)(scaler.ptr(), frame.ptr(), width, height, WIC_FANT),
                "缩放图片",
            )?;
            scaler.ptr()
        };
        let converter = Com::<Converter>::create("创建像素转换器", |out| {
            (factory.table().create_converter)(factory.ptr(), out)
        })?;
        check(
            (converter.table().initialize)(converter.ptr(), source, &PBGRA, 0, null_mut(), 0.0, 0),
            "转换图片格式",
        )?;
        let count = (width * height) as usize;
        let mut pixels = Vec::<u32>::new();
        pixels
            .try_reserve_exact(count)
            .map_err(|_| "图片预览内存不足")?;
        pixels.resize(count, 0);
        check(
            (converter.table().source.copy_pixels)(
                converter.ptr(),
                null(),
                width * 4,
                width * height * 4,
                pixels.as_mut_ptr().cast(),
            ),
            "读取图片像素",
        )?;
        // PBGRA 的颜色已乘透明度，叠到白底只需补足各通道的白色分量。
        for pixel in &mut pixels {
            let white = 255 - (*pixel >> 24);
            *pixel = (*pixel & 0x00ff_ffff) + white * 0x0001_0101;
        }
        Ok(Bitmap {
            width: width as i32,
            height: height as i32,
            pixels,
        })
    }
}

// WIC 对截断的 PNG 和 JPEG 也可能返回成功，用空白像素补齐缺失的行。
fn open_image(path: &Path) -> io::Result<File> {
    let mut file = File::open(path)?;
    let mut header = [0; 8];
    file.read_exact(&mut header)?;
    let marker: &[u8] = if header == *b"\x89PNG\r\n\x1a\n" {
        b"\0\0\0\0IEND\xaeB`\x82"
    } else if header.starts_with(b"\xff\xd8") {
        b"\xff\xd9"
    } else {
        file.rewind()?;
        return Ok(file);
    };
    // 有些相机在图像后附加数据，因此从末尾向前查找，块间保留跨界标记。
    let mut block = [0u8; 8192];
    let mut end = file.seek(SeekFrom::End(0))?;
    loop {
        let start = end.saturating_sub(block.len() as u64);
        let bytes = &mut block[..(end - start) as usize];
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(bytes)?;
        if bytes.windows(marker.len()).rev().any(|part| part == marker) {
            break;
        }
        if start == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "图片数据不完整",
            ));
        }
        end = start + marker.len() as u64 - 1;
    }
    file.rewind()?;
    Ok(file)
}

fn fit(w: u32, h: u32, max_width: u32, max_height: u32) -> Result<(u32, u32), String> {
    // 某些解码器会分配整帧。分别限制源图和输出，兼顾 32 位进程的地址空间。
    if w == 0 || h == 0 || w.max(h) > 65535 || u64::from(w) * u64::from(h) > 64 * 1024 * 1024 {
        return Err("图片尺寸无效或过大".into());
    }
    let scale = (max_width as f64 / w as f64)
        .min(max_height as f64 / h as f64)
        .min(1.0);
    let width = ((w as f64 * scale).round() as u32).max(1);
    let height = ((h as f64 * scale).round() as u32).max(1);
    if width * height > 16 * 1024 * 1024 {
        return Err("预览尺寸过大".into());
    }
    Ok((width, height))
}

fn check(hr: HRESULT, operation: &str) -> Result<(), String> {
    if hr < 0 {
        return Err(format!("{operation}失败（0x{hr:08X}）"));
    }
    Ok(())
}

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

// windows-sys 不包含 WIC 接口。以下按 Windows SDK 的 wincodec.h 声明用到的
// 虚表前缀，省略的方法各占一个指针。使用 WIC 1 工厂，兼容 Windows 7。
const CLSID_FACTORY: GUID = GUID::from_u128(0xcacaf262_9370_4615_a13b_9f5539da4c0a);
const IID_FACTORY: GUID = GUID::from_u128(0xec5ec8a9_c395_4314_9c77_54d7a935ff70);
const PBGRA: GUID = GUID::from_u128(0x6fddc324_4e03_4bfe_b185_3d77768dc910);
const WIC_FANT: u32 = 3;

type Ptr = *mut c_void;
type CreateObject = unsafe extern "system" fn(Ptr, *mut Ptr) -> HRESULT;

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(reserved: *const c_void, mode: u32) -> HRESULT;
    fn CoUninitialize();
    fn CoCreateInstance(
        class: *const GUID,
        outer: Ptr,
        context: u32,
        iid: *const GUID,
        out: *mut Ptr,
    ) -> HRESULT;
}

struct Com<T>(*mut *const T);

impl<T> Com<T> {
    unsafe fn create(
        operation: &str,
        call: impl FnOnce(*mut Ptr) -> HRESULT,
    ) -> Result<Self, String> {
        let mut ptr = null_mut();
        check(call(&mut ptr), operation)?;
        if ptr.is_null() {
            return Err(format!("{operation}失败，未返回接口"));
        }
        Ok(Self(ptr.cast()))
    }

    fn ptr(&self) -> Ptr {
        self.0.cast()
    }

    unsafe fn table(&self) -> &T {
        &**self.0
    }
}

impl<T> Drop for Com<T> {
    fn drop(&mut self) {
        unsafe { ((**self.0.cast::<*const IUnknown_Vtbl>()).Release)(self.ptr()) };
    }
}

#[repr(C)]
struct Factory {
    base: IUnknown_Vtbl,
    unused: [usize; 2],
    create_decoder: unsafe extern "system" fn(Ptr, usize, *const GUID, u32, *mut Ptr) -> HRESULT,
    unused_after_decoder: [usize; 4],
    create_converter: CreateObject,
    create_scaler: CreateObject,
}

#[repr(C)]
struct Decoder {
    base: IUnknown_Vtbl,
    unused: [usize; 10],
    get_frame: unsafe extern "system" fn(Ptr, u32, *mut Ptr) -> HRESULT,
}

#[repr(C)]
struct Source {
    base: IUnknown_Vtbl,
    get_size: unsafe extern "system" fn(Ptr, *mut u32, *mut u32) -> HRESULT,
    unused: [usize; 3],
    copy_pixels: unsafe extern "system" fn(Ptr, *const c_void, u32, u32, *mut u8) -> HRESULT,
}

#[repr(C)]
struct Scaler {
    source: Source,
    initialize: unsafe extern "system" fn(Ptr, Ptr, u32, u32, u32) -> HRESULT,
}

#[repr(C)]
struct Converter {
    source: Source,
    initialize: unsafe extern "system" fn(Ptr, Ptr, *const GUID, u32, Ptr, f64, u32) -> HRESULT,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn preview_preserves_aspect_ratio_and_bounds_allocations() {
        assert_eq!(fit(6000, 4000, 1280, 800).unwrap(), (1200, 800));
        assert_eq!(fit(3, 4000, 100, 20).unwrap(), (1, 20));
        assert_eq!(fit(4000, 3, 20, 100).unwrap(), (20, 1));
        assert_eq!(fit(30, 30, 1280, 800).unwrap(), (30, 30));
        assert!(fit(0, 1, 10, 10).is_err());
        assert!(fit(u32::MAX, u32::MAX, 10, 10).is_err());
        assert!(fit(10000, 10000, 10, 10).is_err());
        assert!(fit(6000, 4000, 6000, 4000).is_err());
    }

    #[test]
    fn decode_by_content_and_release_after_reading() {
        let path = std::env::temp_dir().join(format!("todolist-透明-{}.img", std::process::id()));
        let png = include_bytes!("../tests/image/alpha.png");
        fs::write(&path, png).unwrap();
        let bitmap = decode(&path, 10, 10).unwrap();
        assert_eq!((bitmap.width, bitmap.height), (2, 2));
        assert_eq!(bitmap.pixels, [0xff0000, 0x7fff7f, 0xffffff, 0]);
        fs::write(&path, &png[..png.len() - 12]).unwrap();
        assert!(decode(&path, 10, 10).is_err());
        fs::write(&path, b"not an image").unwrap();
        assert!(decode(&path, 10, 10).is_err());
        fs::remove_file(path).unwrap();
    }
}
