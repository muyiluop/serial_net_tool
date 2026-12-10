//! 插件系统：wasm 插件加载、会话绑定、JSON 界面渲染与在线安装。

pub mod runtime;
pub mod install;
pub mod ui_bridge;

pub use runtime::{LoadedPlugin, PluginManager, PluginOut};

