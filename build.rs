// 构建脚本
//   1) 编译 Slint 界面
//   2) 编译 Win7 兼容层到 target/（供 linker-wrapper*.sh 使用）
//   3) 嵌入 Windows 清单（UAC 管理员 / 高 DPI）与图标
use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=ui/app.slint");
    println!("cargo:rerun-if-changed=res/app.rc");
    println!("cargo:rerun-if-changed=res/app.manifest");
    println!("cargo:rerun-if-changed=res/app.ico");
    println!("cargo:rerun-if-changed=res/win7_compat.c");
    println!("cargo:rerun-if-changed=res/win7_compat32.c");

    // ---------- 1. Slint 界面 ----------
    slint_build::compile_with_config(
        "ui/app.slint",
        slint_build::CompilerConfiguration::new().with_style("fluent".into()),
    )
    .expect("Slint UI 编译失败");

    let target = env::var("TARGET").unwrap_or_default();
    if !target.contains("windows") {
        return;
    }

    let is_32 = target.starts_with("i686");
    let prefix = if is_32 {
        "i686-w64-mingw32"
    } else if target.starts_with("aarch64") {
        "aarch64-w64-mingw32"
    } else {
        "x86_64-w64-mingw32"
    };
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());

    // ---------- 2. Win7 兼容层 ----------
    // 编译到 target/win7_compat{32,}.o（固定路径），由 linker-wrapper 脚本
    // 插入到链接命令行最前面，从而优先于系统导入库解析符号。
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let shim_name = if is_32 { "win7_compat32.o" } else { "win7_compat.o" };
    let shim_src = if is_32 { "res/win7_compat32.c" } else { "res/win7_compat.c" };
    let shim_obj = manifest_dir.join("target").join(shim_name);
    let gcc = format!("{}-gcc", prefix);

    let cc_ok = Command::new(&gcc)
        .args(["-c", "-O2", "-o"])
        .arg(&shim_obj)
        .arg(manifest_dir.join(shim_src))
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    if !cc_ok {
        println!("cargo:warning=Win7 兼容层编译失败，exe 可能无法在 Win7 上运行");
    }

    // ---------- 3. 资源 ----------
    let windres = format!("{}-windres", prefix);
    let res_obj = out_dir.join("app_res.o");

    let res_ok = Command::new(&windres)
        .args(["-I", "res", "res/app.rc", "-O", "coff", "-o"])
        .arg(&res_obj)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    if res_ok {
        println!("cargo:rustc-link-arg-bins={}", res_obj.display());
    } else {
        println!("cargo:warning=资源配置编译失败，exe 将缺少图标与管理员清单");
    }
}
