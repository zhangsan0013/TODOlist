fn main() {
    // 日期选择、文件浏览和 WIC 仅在相应操作首次执行时才需要这些系统库。
    println!("cargo:rustc-link-arg-bin=todolist=delayimp.lib");
    for library in ["COMDLG32.dll", "COMCTL32.dll", "OLE32.dll"] {
        println!("cargo:rustc-link-arg-bin=todolist=/DELAYLOAD:{library}");
    }
}
