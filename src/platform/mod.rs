#[cfg(target_os = "android")]
pub mod downloads;
pub mod notify;
#[cfg(target_os = "android")]
pub mod widget;
#[cfg(not(target_os = "android"))]
pub mod window_state;
