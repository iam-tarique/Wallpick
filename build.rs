use std::env;
use std::ffi::c_void;
use std::fs;
use std::path::PathBuf;

use windows::core::{s, PCSTR};
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCompile, D3DCOMPILE_OPTIMIZATION_LEVEL3};
use windows::Win32::Graphics::Direct3D::ID3DBlob;

fn compile_hlsl(src: &str, entry: PCSTR, target: PCSTR, label: &str) -> Vec<u8> {
    unsafe {
        let mut blob: Option<ID3DBlob> = None;
        let mut err: Option<ID3DBlob> = None;
        let res = D3DCompile(
            src.as_ptr() as *const c_void,
            src.len(),
            None,
            None,
            None,
            entry,
            target,
            D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut blob,
            Some(&mut err),
        );
        if let Err(e) = res {
            let msg = err
                .map(|b| {
                    let s = std::slice::from_raw_parts(
                        b.GetBufferPointer() as *const u8,
                        b.GetBufferSize(),
                    );
                    String::from_utf8_lossy(s).into_owned()
                })
                .unwrap_or_default();
            panic!("HLSL compile failed for {label} ({e}): {msg}");
        }
        let blob = blob.expect("D3DCompile returned null blob");
        std::slice::from_raw_parts(blob.GetBufferPointer() as *const u8, blob.GetBufferSize())
            .to_vec()
    }
}

fn compile_shaders() {
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));
    for (file, prefix) in [
        ("shaders/carousel.hlsl", "carousel"),
        ("shaders/wallfx.hlsl", "wallfx"),
    ] {
        println!("cargo:rerun-if-changed={file}");
        let src =
            fs::read_to_string(file).unwrap_or_else(|e| panic!("failed reading {file}: {e}"));
        let vs = compile_hlsl(&src, s!("VSMain"), s!("vs_5_0"), &format!("{file}:VSMain"));
        let ps = compile_hlsl(&src, s!("PSMain"), s!("ps_5_0"), &format!("{file}:PSMain"));
        fs::write(out_dir.join(format!("{prefix}_vs.cso")), vs).expect("write vs.cso");
        fs::write(out_dir.join(format!("{prefix}_ps.cso")), ps).expect("write ps.cso");
    }
}

fn main() {
    println!("cargo:rerun-if-changed=wallpick.manifest");

    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
        let manifest_path = manifest_dir.join("wallpick.manifest");
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
            manifest_path.display()
        );
    }

    compile_shaders();
}