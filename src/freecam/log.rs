pub fn line(msg: &str) {
    crate::log_tagged("freecam", msg);
}

macro_rules! log_info {
    ($($arg:tt)*) => {
        $crate::freecam::log::line(&format!($($arg)*))
    };
}
pub(crate) use log_info;
