//! exe にアイコンを入れる（エクスプローラー・タスクバー・ウィンドウで使われる）。
//!
//! 絵は `src/icon.rs` で描き、リソースへの変換は windres（ビルドに要る WinLibs のもの）で行う。

use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "src/icon.rs"]
mod icon;

/// Windows が表示の倍率ごとに使う大きさ
const SIZES: [u32; 8] = [16, 20, 24, 32, 40, 48, 64, 256];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/icon.rs");

    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    std::fs::write(out.join("app.ico"), ico()).expect("アイコンを書き出せません");
    // GPUI は、番号 1 のアイコンをウィンドウに使う
    std::fs::write(out.join("app.rc"), "1 ICON \"app.ico\"\n").expect("app.rc を書き出せません");
    let object = compile(&out);
    println!(
        "cargo:rustc-link-arg-bin=project-bridge={}",
        object.display()
    );
}

fn compile(dir: &Path) -> PathBuf {
    let status = Command::new("windres")
        .current_dir(dir)
        .args(["app.rc", "-O", "coff", "-o", "app-icon.o"])
        .status()
        .expect("windres を起動できません（WinLibs が PATH に要ります）");
    assert!(status.success(), "windres がアイコンを変換できません");
    dir.join("app-icon.o")
}

/// すべての大きさを入れた ICO ファイルの中身
fn ico() -> Vec<u8> {
    let images: Vec<_> = SIZES.iter().map(|&size| (size, image(size))).collect();
    let mut file = Vec::new();
    push_u16(&mut file, &[0, 1, images.len() as u16]);
    let mut offset = 6 + 16 * images.len() as u32;
    for (size, data) in &images {
        // 256 は 0 と書く決まり
        file.extend([*size as u8, *size as u8, 0, 0]);
        push_u16(&mut file, &[1, 32]);
        push_u32(&mut file, &[data.len() as u32, offset]);
        offset += data.len() as u32;
    }
    for (_, data) in images {
        file.extend(data);
    }
    file
}

/// 1 つの大きさの絵（32 ビットのビットマップと、使わないマスク）
fn image(size: u32) -> Vec<u8> {
    let mask_len = size.div_ceil(32) * 4 * size;
    let mut data = Vec::new();
    // 高さは、絵とマスクを合わせた分を書く決まり
    push_u32(&mut data, &[40, size, size * 2]);
    push_u16(&mut data, &[1, 32]);
    push_u32(&mut data, &[0, size * size * 4 + mask_len, 0, 0, 0, 0]);
    // 行は下から、色は BGRA の順
    for row in icon::rgba(size).chunks_exact(size as usize * 4).rev() {
        for pixel in row.as_chunks::<4>().0 {
            data.extend([pixel[2], pixel[1], pixel[0], pixel[3]]);
        }
    }
    data.resize(data.len() + mask_len as usize, 0);
    data
}

fn push_u16(out: &mut Vec<u8>, values: &[u16]) {
    out.extend(values.iter().flat_map(|v| v.to_le_bytes()));
}

fn push_u32(out: &mut Vec<u8>, values: &[u32]) {
    out.extend(values.iter().flat_map(|v| v.to_le_bytes()));
}
