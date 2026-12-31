use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub type BoxFuture = Pin<Box<dyn Future<Output = ()> + Send + 'static>>;

/// Platform-agnostic event sink implemented by Tauri (`AppHandle::emit`) on Desktop,
/// Swift UniFFI callback on iOS/tvOS, and Kotlin JNI callback on Android/Android TV.
pub trait CoreEventSink: Send + Sync + 'static {
    fn emit_json(&self, event: &str, payload: serde_json::Value);
}

/// Platform-agnostic async task spawner so core services (`ProxyManager`, `DownloadManager`)
/// never depend on `tauri::async_runtime`.
pub trait CoreSpawner: Send + Sync + 'static {
    fn spawn(&self, fut: BoxFuture);
}

/// Platform-agnostic secret storage trait for future mobile/TV native vaults
/// (iOS/tvOS Keychain, Android Keystore, Desktop DPAPI/Keychain).
pub trait SecretVault: Send + Sync + 'static {
    fn seal(&self, plaintext: &str) -> Result<String, String>;
    fn open(&self, ciphertext: &str) -> Result<String, String>;
}

/// No-op event sink for headless unit tests, CLI tools, or silent background workers.
pub struct NoopEventSink;

impl CoreEventSink for NoopEventSink {
    fn emit_json(&self, _event: &str, _payload: serde_json::Value) {}
}

/// Tokio handle spawner for headless tests & native mobile runtimes.
pub struct TokioHandleSpawner(pub tokio::runtime::Handle);

impl CoreSpawner for TokioHandleSpawner {
    fn spawn(&self, fut: BoxFuture) {
        self.0.spawn(fut);
    }
}

pub fn spawn_core<F>(spawner: &Arc<dyn CoreSpawner>, fut: F)
where
    F: Future<Output = ()> + Send + 'static,
{
    spawner.spawn(Box::pin(fut));
}
