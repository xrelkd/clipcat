//! Platform-specific clipboard backends.

#[cfg(all(
    unix,
    not(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "android",
        target_os = "emscripten"
    ))
))]
/// Linux clipboard backend implementations.
pub mod linux;
