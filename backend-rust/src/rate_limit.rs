use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

struct RateLimitState {
    entries: HashMap<String, Vec<Instant>>,
    last_prune: Instant,
}

#[derive(Clone)]
pub struct RateLimiter {
    state: Arc<Mutex<RateLimitState>>,
    max_attempts: usize,
    window: Duration,
}

impl RateLimiter {
    pub fn new(max_attempts: usize, window_secs: u64) -> Self {
        Self {
            state: Arc::new(Mutex::new(RateLimitState {
                entries: HashMap::new(),
                last_prune: Instant::now(),
            })),
            max_attempts,
            window: Duration::from_secs(window_secs),
        }
    }

    fn maybe_prune(guard: &mut RateLimitState, now: Instant, window: Duration) {
        let cutoff = now.checked_sub(window).unwrap_or(now);
        if guard.entries.len() >= 128 || now.duration_since(guard.last_prune) >= window {
            guard.entries.retain(|_, times| {
                times.retain(|&t| t > cutoff);
                !times.is_empty()
            });
            guard.last_prune = now;
        }
    }

    /// Memeriksa apakah key saat ini sedang diblokir karena melebihi batas kegagalan
    pub async fn is_blocked(&self, key: &str) -> bool {
        let mut guard = self.state.lock().await;
        let now = Instant::now();
        let cutoff = now.checked_sub(self.window).unwrap_or(now);
        Self::maybe_prune(&mut guard, now, self.window);

        if let Some(entry) = guard.entries.get_mut(key) {
            entry.retain(|&t| t > cutoff);
            let blocked = entry.len() >= self.max_attempts;
            if entry.is_empty() {
                guard.entries.remove(key);
            }
            blocked
        } else {
            false
        }
    }

    /// Memeriksa beberapa kunci sekaligus (misalnya kunci IP dan kunci username/akun).
    pub async fn is_any_blocked(&self, keys: &[String]) -> bool {
        let mut guard = self.state.lock().await;
        let now = Instant::now();
        let cutoff = now.checked_sub(self.window).unwrap_or(now);
        Self::maybe_prune(&mut guard, now, self.window);

        for key in keys {
            if let Some(entry) = guard.entries.get_mut(key) {
                entry.retain(|&t| t > cutoff);
                if entry.len() >= self.max_attempts {
                    return true;
                }
            }
        }
        false
    }

    /// Mencatat 1 kali percobaan gagal
    pub async fn record_failure(&self, key: &str) {
        let mut guard = self.state.lock().await;
        let now = Instant::now();
        let cutoff = now.checked_sub(self.window).unwrap_or(now);
        Self::maybe_prune(&mut guard, now, self.window);

        let entry = guard.entries.entry(key.to_string()).or_default();
        entry.retain(|&t| t > cutoff);
        entry.push(now);
    }

    /// Mencatat kegagalan untuk beberapa kunci sekaligus (misalnya per-IP dan per-username).
    pub async fn record_failure_keys(&self, keys: &[String]) {
        let mut guard = self.state.lock().await;
        let now = Instant::now();
        let cutoff = now.checked_sub(self.window).unwrap_or(now);
        Self::maybe_prune(&mut guard, now, self.window);

        for key in keys {
            let entry = guard.entries.entry(key.clone()).or_default();
            entry.retain(|&t| t > cutoff);
            entry.push(now);
        }
    }

    /// Mengatur ulang kegagalan saat percobaan berhasil
    pub async fn reset(&self, key: &str) {
        let mut guard = self.state.lock().await;
        guard.entries.remove(key);
    }

    /// Mengatur ulang daftar kunci saat percobaan berhasil
    pub async fn reset_keys(&self, keys: &[String]) {
        let mut guard = self.state.lock().await;
        for key in keys {
            guard.entries.remove(key);
        }
    }

    /// Kompatibilitas mundur
    pub async fn check(&self, key: &str) -> bool {
        !self.is_blocked(key).await
    }

    #[cfg(test)]
    pub(crate) async fn tracked_key_count(&self) -> usize {
        self.state.lock().await.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn prunes_expired_entries_instead_of_growing_unbounded() {
        let limiter = RateLimiter::new(3, 0);
        for i in 0..150 {
            limiter.record_failure(&format!("ip:192.0.2.{}", i)).await;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
        assert!(!limiter.is_blocked("ip:fresh").await);
        assert!(
            limiter.tracked_key_count().await <= 1,
            "entri kedaluwarsa harus dibersihkan"
        );
    }

    #[tokio::test]
    async fn enforces_per_ip_and_per_account_independently() {
        let limiter = RateLimiter::new(2, 60);
        let k_ip1 = vec!["ip:10.0.0.1".to_string(), "acct:alice".to_string()];
        limiter.record_failure_keys(&k_ip1).await;
        limiter.record_failure_keys(&k_ip1).await;

        let k_ip2_same_acct = vec!["ip:10.0.0.2".to_string(), "acct:alice".to_string()];
        assert!(limiter.is_any_blocked(&k_ip2_same_acct).await);

        let k_ip2_other_acct = vec!["ip:10.0.0.2".to_string(), "acct:bob".to_string()];
        assert!(!limiter.is_any_blocked(&k_ip2_other_acct).await);
    }
}
