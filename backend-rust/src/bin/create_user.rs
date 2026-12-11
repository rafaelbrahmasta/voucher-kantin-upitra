use sqlx::postgres::PgPoolOptions;
use std::env;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    dotenvy::dotenv().ok();

    let args: Vec<String> = env::args().collect();
    if args.len() < 5 {
        eprintln!("============================================================");
        eprintln!("CLI Pembuat Akun Pengguna (Argon2id Hash Aman)");
        eprintln!("============================================================");
        eprintln!("Penggunaan:");
        eprintln!("  cargo run --bin create_user -- <role> <username> <display_name> <password>");
        eprintln!();
        eprintln!("Contoh:");
        eprintln!("  cargo run --bin create_user -- admin admin.it \"Admin Super IT\" \"KatasandiKuat#2026\"");
        eprintln!("  cargo run --bin create_user -- finance biro.keuangan \"Biro Keuangan UPITRA\" \"KeuanganKuat#2026\"");
        eprintln!("============================================================");
        std::process::exit(1);
    }

    let role = &args[1];
    let username = &args[2];
    let display_name = &args[3];
    let password = &args[4];

    if role != "admin" && role != "finance" {
        eprintln!("❌ Error: Role hanya boleh 'admin' atau 'finance'");
        std::process::exit(1);
    }

    if password.len() < 8 {
        eprintln!("❌ Error: Password minimal 8 karakter demi keamanan.");
        std::process::exit(1);
    }

    let db_url = env::var("DATABASE_URL").expect("DATABASE_URL harus diset di .env");
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&db_url)
        .await?;

    // Hash password dengan Argon2id
    let password_hash = voucher_kantin_backend::crypto::hash_password(password)
        .map_err(|e| format!("Gagal melakukan hash password: {}", e))?;

    // Jangan pernah menimpa role akun yang sudah ada secara diam-diam.
    let existing: Option<(i64, String)> = sqlx::query_as(
        "SELECT id, role::text AS role FROM users WHERE LOWER(username) = LOWER($1) LIMIT 1",
    )
    .bind(username)
    .fetch_optional(&pool)
    .await?;

    let row_id: i64 = if let Some((existing_id, existing_role)) = existing {
        if existing_role != *role {
            eprintln!(
                "❌ Error: Akun '{}' (ID {}) sudah terdaftar dengan peran '{}'. Menolak menimpa peran secara diam-diam menjadi '{}'.",
                username, existing_id, existing_role, role
            );
            std::process::exit(1);
        }
        sqlx::query_scalar(
            r#"
            UPDATE users
            SET password_hash = $2,
                display_name = $3,
                is_active = true,
                failed_logins = 0,
                locked_until = NULL,
                session_version = session_version + 1
            WHERE id = $1
            RETURNING id
            "#,
        )
        .bind(existing_id)
        .bind(&password_hash)
        .bind(display_name)
        .fetch_one(&pool)
        .await?
    } else {
        sqlx::query_scalar(
            r#"
            INSERT INTO users (role, username, password_hash, display_name, is_active)
            VALUES ($1::user_role, $2, $3, $4, true)
            RETURNING id
            "#,
        )
        .bind(role)
        .bind(username)
        .bind(&password_hash)
        .bind(display_name)
        .fetch_one(&pool)
        .await?
    };

    println!("============================================================");
    println!("✅ Akun pengguna berhasil dibuat / diperbarui!");
    println!("   ID           : {}", row_id);
    println!("   Peran (Role) : {}", role);
    println!("   Username     : {}", username);
    println!("   Nama Tampilan: {}", display_name);
    println!("   Metode Hash  : Argon2id (Garansi Enkripsi Kuat)");
    println!("============================================================");

    Ok(())
}
