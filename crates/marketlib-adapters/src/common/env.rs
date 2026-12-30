/// A non-empty environment variable.
// Unused when only providers without tokens are enabled.
#[allow(dead_code)]
pub fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}
