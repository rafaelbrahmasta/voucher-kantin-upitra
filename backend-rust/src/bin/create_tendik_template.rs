//! CLI: buat template Excel tendik (staff non-dosen).
//! Jalankan: cargo run --bin create_tendik_template
//! Output: data/template_tendik.xlsx

use std::path::Path;
use voucher_kantin_backend::employee_importer::build_tendik_template_bytes;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out_dir = if Path::new("data").exists() || !Path::new("../data").exists() {
        Path::new("data")
    } else {
        Path::new("../data")
    };
    std::fs::create_dir_all(out_dir)?;
    let out_path = out_dir.join("template_tendik.xlsx");

    let bytes = build_tendik_template_bytes()?;
    std::fs::write(&out_path, bytes)?;
    println!("✅ Template tendik tersimpan di: {}", out_path.display());
    Ok(())
}
