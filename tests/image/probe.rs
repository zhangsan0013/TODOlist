#[path = "../../src/image.rs"]
mod image;

use image::{decode, Bitmap};
use std::collections::VecDeque;
use std::hint::black_box;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::time::Instant;
use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleA;
use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

fn memory() -> PROCESS_MEMORY_COUNTERS_EX {
    let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
    let ptr = &mut counters as *mut PROCESS_MEMORY_COUNTERS_EX;
    let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    assert_ne!(
        unsafe { GetProcessMemoryInfo(GetCurrentProcess(), ptr.cast(), size) },
        0
    );
    counters
}

fn cpu() -> u64 {
    let (mut start, mut exit, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    assert_ne!(
        unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut start,
                &mut exit,
                &mut kernel,
                &mut user,
            )
        },
        0
    );
    let ticks = |t: FILETIME| ((t.dwHighDateTime as u64) << 32) | t.dwLowDateTime as u64;
    ticks(kernel) + ticks(user)
}

fn verify(dir: &Path) {
    for (name, color) in [("a/same.png", 0xff0000), ("b/same.png", 0x0000ff)] {
        let img = decode(&dir.join(name), 9, 4).unwrap();
        assert_eq!((img.width, img.height), (8, 4));
        assert_eq!(img.pixels, vec![color; 32]);
    }
    let copy = dir.join(format!("{}.img", std::process::id()));
    std::fs::copy(dir.join("透明.png"), &copy).unwrap();
    let img = decode(&copy, 32, 16).unwrap();
    std::fs::remove_file(copy).unwrap();
    assert_eq!(img.pixels, [0xff0000, 0x7fff7f, 0xffffff, 0]);
    for file in [
        "corrupt.jpg",
        "truncated.jpg",
        "truncated.png",
        "oversize.bmp",
        "missing.img",
    ] {
        assert!(decode(&dir.join(file), 320, 200).is_err(), "{file}");
    }
    let large = dir.join("large.png");
    assert!(decode(&large, 0, 200).is_err());
    assert!(decode(&large, u32::MAX, u32::MAX).is_err());
    // 预览关闭后丢弃结果，验证工作线程独立完成释放。
    let (tx, rx) = std::sync::mpsc::channel();
    drop(rx);
    std::thread::spawn(move || {
        let result = decode(&large, 1280, 800).unwrap();
        assert_eq!((result.width, result.height), (1200, 800));
        assert!(tx.send(result).is_err());
    })
    .join()
    .unwrap();
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    let (case, method) = (args[1].as_str(), args[2].as_str());
    let dir = Path::new("target/wic/fixtures");
    if case == "verify" {
        return verify(dir);
    }
    let (width, height, limit) = match method {
        "text" => (0, 0, 0),
        "full" => (4032, 3024, 0),
        "fit" => (1280, 800, 0),
        "fit_cache" => (1280, 800, 8 * 1024 * 1024),
        "thumb" => (320, 200, 0),
        "thumb_cache" => (320, 200, 1024 * 1024),
        _ => panic!("unknown method"),
    };
    let mut cache: VecDeque<(PathBuf, Bitmap)> = VecDeque::new();
    let mut bytes = 0;
    let mut hits = 0;
    let start_cpu = cpu();
    let start = Instant::now();
    if case == "text" {
        for i in 0..1000 {
            black_box(format!("待办 {i}"));
        }
        assert!(unsafe { GetModuleHandleA(b"WindowsCodecs.dll\0".as_ptr()) }.is_null());
    } else {
        let count = if case.starts_with("large") { 1 } else { 8 };
        for i in 0..count {
            let idx = if case == "repeat" { i % 2 } else { i };
            let ext = if idx % 2 == 0 { "jpg" } else { "png" };
            let path = if count == 1 {
                dir.join(case)
            } else {
                dir.join(format!("{idx}.{ext}"))
            };
            if let Some(index) = cache.iter().position(|(p, _)| *p == path) {
                let hit = cache.remove(index).unwrap();
                black_box(&hit.1.pixels);
                cache.push_back(hit);
                hits += 1;
                continue;
            }
            let bitmap = decode(&path, width, height).unwrap();
            black_box(&bitmap.pixels);
            let size = bitmap.pixels.capacity() * 4;
            if size > limit {
                continue;
            }
            while bytes + size > limit {
                bytes -= cache.pop_front().unwrap().1.pixels.capacity() * 4;
            }
            bytes += size;
            cache.push_back((path, bitmap));
        }
    }
    let wall_ms = start.elapsed().as_secs_f64() * 1000.0;
    let cpu_ms = (cpu() - start_cpu) as f64 / 10000.0;
    let held = memory();
    drop(cache);
    let after = memory();
    let mib = |size: usize| size as f64 / 1048576.0;
    println!(
        "{case},{method},{wall_ms:.3},{cpu_ms:.3},{:.2},{:.2},{:.2},{:.2},{:.2},{hits}",
        mib(held.PeakWorkingSetSize),
        mib(held.PeakPagefileUsage),
        mib(held.PrivateUsage),
        mib(after.PrivateUsage),
        mib(bytes)
    );
}
