"""独立构建探针。工作目录和输出固定在项目及其 target/wic 下。"""
import csv
import os
from pathlib import Path
import shutil
from statistics import median
import subprocess

from fixtures import generate, ROOT


MANIFEST = '''[package]
name = "wic-probe"
version = "0.1.0"
edition = "2021"
[dependencies]
windows-sys = { version = "=0.61.2", features = [
    "Win32_Foundation", "Win32_System_ProcessStatus", "Win32_System_Threading",
    "Win32_System_LibraryLoader"
] }
[profile.release]
opt-level = "z"
lto = true
codegen-units = 1
panic = "abort"
strip = true
[[bin]]
name = "wic-probe"
path = "../../tests/image/probe.rs"
'''


def run():
    work = ROOT.parent
    os.chdir(work.parents[1])
    manifest = work / "Cargo.toml"
    manifest.write_text(MANIFEST, encoding="utf-8")
    cargo = shutil.which("cargo") or Path.home() / ".cargo" / "bin" / "cargo.exe"
    cases = [("text", "text"), ("large.jpg", "fit"), ("large.png", "fit")]
    cases += [(scenario, method) for scenario in ("repeat", "different")
              for method in ("full", "fit", "fit_cache", "thumb", "thumb_cache")]
    with (work / "results.csv").open("w", newline="") as output:
        writer = csv.writer(output)
        writer.writerow("arch,round,case,method,wall_ms,cpu_ms,peak_ws_mib,peak_commit_mib,held_mib,after_mib,cache_mib,hits".split(","))
        for arch in ("x86_64", "i686"):
            target = f"{arch}-pc-windows-msvc"
            subprocess.run([cargo, "build", "--manifest-path", manifest, "--release", "--target", target,
                            "--target-dir", work / "target"], check=True)
            exe = work / "target" / target / "release" / "wic-probe.exe"
            subprocess.run([exe, "verify", "fit"], check=True)
            for case, method in cases:
                rows = []
                for i in range(3):
                    row = subprocess.check_output([exe, case, method], text=True).strip().split(",")
                    writer.writerow([arch, i + 1, *row])
                    rows.append([float(v) for v in row[2:]])
                output.flush()
                print(arch, case, method, *map(median, zip(*rows)), flush=True)


if __name__ == "__main__":
    generate()
    run()
