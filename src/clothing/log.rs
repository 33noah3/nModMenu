pub fn line(msg: &str) {
    crate::log_tagged("clothing", msg);
}

macro_rules! log_info {
    ($($arg:tt)*) => {
        $crate::clothing::log::line(&format!($($arg)*))
    };
}
pub(crate) use log_info;
