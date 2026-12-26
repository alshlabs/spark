mod app_icon;
mod config;
mod handlers;
mod main;

pub use self::main::ServeCommand;
pub use self::main::main;
#[cfg(test)]
mod test;
