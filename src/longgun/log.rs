pub fn line(msg: &str) {
    crate::log_tagged("longgun", msg);
}

macro_rules! log_info {
    ($($arg:tt)*) => {
        $crate::longgun::log::line(&format!($($arg)*))
    };
}
pub(crate) use log_info;
