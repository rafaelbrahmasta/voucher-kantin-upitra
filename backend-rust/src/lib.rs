pub mod cancel_stale_payouts;
pub mod close_day;
pub mod config;
pub mod cookies;
pub mod crypto;
pub mod csrf;
pub mod db;
pub mod demo_seed;
pub mod employee_importer;
pub mod employee_normalization;
pub mod issuer;
pub mod mail;
pub mod mail_worker;
pub mod mailer;
pub mod models;
pub mod monthly_xlsx;
pub mod net;
pub mod rate_limit;
pub mod receipt_pdf;
pub mod routes;
pub mod simpeg_client;
pub mod verify_audit;

use sqlx::PgPool;

pub struct AppState {
    pub pool: PgPool,
    pub config: config::Config,
    pub rate_limiter_code: rate_limit::RateLimiter,
    pub rate_limiter_short_code: rate_limit::RateLimiter,
    pub rate_limiter_pair: rate_limit::RateLimiter,
    pub rate_limiter_login: rate_limit::RateLimiter,
}
