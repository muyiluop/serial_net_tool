//! 插件运行时：wasmtime 加载 wasm 插件、转发会话事件、收集插件输出。

use std::path::{Path, PathBuf};

use serde_json::Value;
use wasmtime::{
    Caller, Config, Engine, Extern, Instance, Linker, Memory, Module, OptLevel, Store, StoreLimits,
    StoreLimitsBuilder, Val,
};

use snp_plugin_abi::{Manifest, ProtocolInfo, Registration, ToolInfo};

const FUEL_PER_CALL: u64 = 50_000_000;
const MAX_MEMORY: usize = 64 << 20;

/// 插件在运行期产生、需要宿主执行的动作。
#[derive(Clone, Debug)]
pub enum PluginOut {
    Send {
        session: u64,
        data: Vec<u8>,
    },
    Log {
        plugin: String,
        level: i32,
        message: String,
    },
    SaveConfig {
        plugin: String,
        protocol: String,
        session: u64,
        json: String,
    },
    /// 工具类插件：把文本填进当前会话的发送区。
    FillSend {
        text: String,
    },
}

#[derive(Default)]
pub struct HostState {
    pub out: Vec<PluginOut>,
    pub current: Option<(String, String)>,
    limits: Option<StoreLimits>,
}

impl HostState {
    fn new() -> Self {
        Self {
            out: Vec::new(),
            current: None,
            limits: Some(StoreLimitsBuilder::new().memory_size(MAX_MEMORY).build()),
        }
    }
}

pub struct PluginManager {
    engine: Engine,
    pub plugins: Vec<LoadedPlugin>,
    dir: PathBuf,
}

pub struct LoadedPlugin {
    pub manifest: Manifest,
    pub dir: PathBuf,
    pub enabled: bool,
    pub error: Option<String>,
    runtime: Option<Runtime>,
}

struct Runtime {
    store: Store<HostState>,
    instance: Instance,
    registration: Registration,
}

impl PluginManager {
    pub fn new(dir: PathBuf) -> Self {
        let mut config = Config::new();
        config.consume_fuel(true);
        config.cranelift_opt_level(OptLevel::Speed);
        let engine = Engine::new(&config).expect("wasmtime engine");
        Self {
            engine,
            plugins: Vec::new(),
            dir,
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// 扫描插件目录并（重新）加载。
    pub fn reload(&mut self, disabled: &[String]) {
        self.plugins.clear();
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return;
        };
        let mut dirs: Vec<PathBuf> = entries
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort();
        for dir in dirs {
            let manifest_path = dir.join("manifest.json");
            if !manifest_path.exists() {
                continue;
            }
            let name = dir
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let manifest = match read_manifest(&manifest_path) {
                Ok(m) => m,
                Err(e) => {
                    self.plugins.push(LoadedPlugin {
                        manifest: Manifest {
                            schema: 1,
                            id: name,
                            version: "?".into(),
                            api: 0,
                            name_zh: String::new(),
                            name_en: String::new(),
                            description_zh: String::new(),
                            description_en: String::new(),
                            authors: Vec::new(),
                            wasm: String::new(),
                            sha256: None,
                            permissions: Vec::new(),
                        },
                        dir,
                        enabled: false,
                        error: Some(format!("manifest.json 解析失败：{e}")),
                        runtime: None,
                    });
                    continue;
                }
            };
            let enabled = !disabled.iter().any(|d| d == &manifest.id);
            let mut plugin = LoadedPlugin {
                dir: dir.clone(),
                manifest,
                enabled,
                error: None,
                runtime: None,
            };
            if enabled {
                match self.instantiate(&plugin) {
                    Ok(rt) => plugin.runtime = Some(rt),
                    Err(e) => {
                        plugin.error = Some(e);
                        plugin.enabled = false;
                    }
                }
            }
            self.plugins.push(plugin);
        }
    }

    fn instantiate(&self, plugin: &LoadedPlugin) -> Result<Runtime, String> {
        let manifest = &plugin.manifest;
        if manifest.api != snp_plugin_abi::ABI_VERSION {
            return Err(format!(
                "插件接口版本 {} 与宿主 {} 不匹配",
                manifest.api,
                snp_plugin_abi::ABI_VERSION
            ));
        }
        let wasm_path = plugin.dir.join(&manifest.wasm);
        let bytes = std::fs::read(&wasm_path)
            .map_err(|e| format!("读取 {} 失败：{e}", wasm_path.display()))?;
        if let Some(expected) = &manifest.sha256 {
            let actual = sha256_hex(&bytes);
            if !expected.eq_ignore_ascii_case(&actual) {
                return Err("sha256 校验失败，文件可能被修改".into());
            }
        }
        let module =
            Module::new(&self.engine, &bytes).map_err(|e| format!("wasm 加载失败：{e}"))?;
        let mut store = Store::new(&self.engine, HostState::new());
        store.limiter(|s| s.limits.as_mut().expect("limits"));
        store.set_fuel(FUEL_PER_CALL).map_err(|e| e.to_string())?;
        let linker = build_linker(&self.engine)?;
        let instance = linker
            .instantiate(&mut store, &module)
            .map_err(|e| format!("实例化失败：{e}"))?;

        let abi = instance
            .get_typed_func::<(), i32>(&mut store, snp_plugin_abi::export::ABI)
            .map_err(|_| "插件缺少 snp_abi 导出".to_owned())?
            .call(&mut store, ())
            .map_err(|e| format!("snp_abi 调用失败：{e}"))?;
        if abi != snp_plugin_abi::ABI_VERSION {
            return Err(format!(
                "插件 ABI {abi} 与宿主 {} 不一致",
                snp_plugin_abi::ABI_VERSION
            ));
        }

        let register = instance
            .get_typed_func::<(), i64>(&mut store, snp_plugin_abi::export::REGISTER)
            .map_err(|_| "插件缺少 snp_register 导出".to_owned())?
            .call(&mut store, ())
            .map_err(|e| format!("snp_register 调用失败：{e}"))?;
        let packed = register as u64;
        let (ptr, len) = ((packed >> 32) as u32, packed as u32);
        let registration: Registration = if ptr == 0 || len == 0 {
            Registration::default()
        } else {
            let memory = instance
                .get_memory(&mut store, "memory")
                .ok_or_else(|| "插件缺少 memory 导出".to_owned())?;
            let data = memory.data(&store);
            let slice = data
                .get(ptr as usize..(ptr as usize + len as usize))
                .ok_or_else(|| "注册信息越界".to_owned())?;
            serde_json::from_slice(slice).map_err(|e| format!("注册信息不是合法 JSON：{e}"))?
        };
        if let Ok(free) =
            instance.get_typed_func::<(i32, i32), ()>(&mut store, snp_plugin_abi::export::FREE)
        {
            let _ = free.call(&mut store, (ptr as i32, len as i32));
        }

        Ok(Runtime {
            store,
            instance,
            registration,
        })
    }

    fn find(&self, plugin: &str) -> Option<usize> {
        self.plugins
            .iter()
            .position(|p| p.manifest.id == plugin && p.enabled && p.runtime.is_some())
    }

    fn protocol_index(&self, plugin: &str, protocol: &str) -> Option<usize> {
        let idx = self.find(plugin)?;
        let rt = self.plugins[idx].runtime.as_ref()?;
        rt.registration
            .protocols
            .iter()
            .position(|p| p.id == protocol)
    }

    fn tool_index(&self, plugin: &str, tool: &str) -> Option<usize> {
        let idx = self.find(plugin)?;
        let rt = self.plugins[idx].runtime.as_ref()?;
        rt.registration.tools.iter().position(|t| t.id == tool)
    }

    fn with_runtime<T>(
        &mut self,
        plugin: &str,
        f: impl FnOnce(&mut Runtime) -> Result<T, String>,
    ) -> Result<T, String> {
        let idx = self
            .find(plugin)
            .ok_or_else(|| format!("插件 {plugin} 未加载"))?;
        let rt = self.plugins[idx]
            .runtime
            .as_mut()
            .ok_or_else(|| "插件运行时不可用".to_owned())?;
        f(rt)
    }

    pub fn protocol_info(&self, plugin: &str, protocol: &str) -> Option<&ProtocolInfo> {
        let idx = self.find(plugin)?;
        let rt = self.plugins[idx].runtime.as_ref()?;
        rt.registration.protocols.iter().find(|p| p.id == protocol)
    }

    /// 列出所有可用协议（插件 id + 协议信息）。
    pub fn protocols(&self) -> Vec<(&str, &ProtocolInfo)> {
        let mut out = Vec::new();
        for plugin in &self.plugins {
            if let Some(rt) = &plugin.runtime {
                for proto in &rt.registration.protocols {
                    out.push((plugin.manifest.id.as_str(), proto));
                }
            }
        }
        out
    }

    /// 列出所有可用的工具（插件 id + 工具信息）。
    pub fn tools(&self) -> Vec<(&str, &ToolInfo)> {
        let mut out = Vec::new();
        for plugin in &self.plugins {
            if let Some(rt) = &plugin.runtime {
                for tool in &rt.registration.tools {
                    out.push((plugin.manifest.id.as_str(), tool));
                }
            }
        }
        out
    }

    /// 协议是否支持该会话类型。
    pub fn supports(proto: &ProtocolInfo, kind: &str) -> bool {
        proto.kinds.is_empty() || proto.kinds.iter().any(|k| k == kind || k == "*")
    }

    pub fn attach(
        &mut self,
        plugin: &str,
        protocol: &str,
        session: u64,
        kind: &str,
        config: &Value,
    ) -> Result<(), String> {
        let proto_idx = self
            .protocol_index(plugin, protocol)
            .ok_or_else(|| format!("协议 {protocol} 不存在"))? as u32;
        let cfg = config.to_string();
        self.with_runtime(plugin, |rt| {
            rt.store.data_mut().current = Some((plugin.to_owned(), protocol.to_owned()));
            let kind_ptr = rt.write(kind.as_bytes())?;
            let cfg_ptr = rt.write(cfg.as_bytes())?;
            let res = rt.call(
                snp_plugin_abi::export::PROTOCOL_ATTACH,
                &[
                    Val::I32(proto_idx as i32),
                    Val::I64(session as i64),
                    Val::I32(kind_ptr as i32),
                    Val::I32(kind.len() as i32),
                    Val::I32(cfg_ptr as i32),
                    Val::I32(cfg.len() as i32),
                ],
            );
            rt.free(kind_ptr, kind.len() as u32);
            rt.free(cfg_ptr, cfg.len() as u32);
            res.map(|_| ())
        })
    }

    /// 只取插件导出的配置（不销毁实例）。
    pub fn save(&mut self, plugin: &str, protocol: &str, session: u64) -> Option<String> {
        let proto_idx = self.protocol_index(plugin, protocol)? as u32;
        let result: Result<String, String> = self.with_runtime(plugin, |rt| {
            let out = rt.call(
                snp_plugin_abi::export::PROTOCOL_SAVE,
                &[Val::I32(proto_idx as i32), Val::I64(session as i64)],
            )?;
            let value = out.first().ok_or_else(|| "没有返回值".to_owned())?;
            rt.take_string(value)
        });
        result.ok()
    }

    /// 保存配置并销毁实例。
    pub fn detach(&mut self, plugin: &str, protocol: &str, session: u64) -> Option<String> {
        let proto_idx = self.protocol_index(plugin, protocol)? as u32;
        let result: Result<String, String> = self.with_runtime(plugin, |rt| {
            let saved = rt
                .call(
                    snp_plugin_abi::export::PROTOCOL_SAVE,
                    &[Val::I32(proto_idx as i32), Val::I64(session as i64)],
                )
                .ok()
                .and_then(|out| out.first().and_then(|v| rt.take_string(v).ok()));
            let _ = rt.call(
                snp_plugin_abi::export::PROTOCOL_DETACH,
                &[Val::I32(proto_idx as i32), Val::I64(session as i64)],
            );
            Ok(saved.unwrap_or_default())
        });
        result.ok().filter(|s| !s.is_empty())
    }

    pub fn rx(
        &mut self,
        plugin: &str,
        protocol: &str,
        session: u64,
        data: &[u8],
        peer: Option<&str>,
    ) {
        let Some(proto_idx) = self.protocol_index(plugin, protocol) else {
            return;
        };
        let peer = peer.unwrap_or("");
        let _ = self.with_runtime(plugin, |rt| {
            rt.store.data_mut().current = Some((plugin.to_owned(), protocol.to_owned()));
            let ptr = rt.write(data)?;
            let peer_ptr = rt.write(peer.as_bytes())?;
            let res = rt.call(
                snp_plugin_abi::export::PROTOCOL_RX,
                &[
                    Val::I32(proto_idx as i32),
                    Val::I64(session as i64),
                    Val::I32(ptr as i32),
                    Val::I32(data.len() as i32),
                    Val::I32(peer_ptr as i32),
                    Val::I32(peer.len() as i32),
                ],
            );
            rt.free(ptr, data.len() as u32);
            rt.free(peer_ptr, peer.len() as u32);
            res.map(|_| ())
        });
    }

    pub fn tick(&mut self, plugin: &str, protocol: &str, session: u64, now_ms: u64) {
        let Some(proto_idx) = self.protocol_index(plugin, protocol) else {
            return;
        };
        let _ = self.with_runtime(plugin, |rt| {
            rt.call(
                snp_plugin_abi::export::PROTOCOL_TICK,
                &[
                    Val::I32(proto_idx as i32),
                    Val::I64(session as i64),
                    Val::I64(now_ms as i64),
                ],
            )
            .map(|_| ())
        });
    }

    pub fn ui(&mut self, plugin: &str, protocol: &str, session: u64) -> Option<Value> {
        let proto_idx = self.protocol_index(plugin, protocol)?;
        let plugin_id = plugin.to_owned();
        self.with_runtime(&plugin_id, |rt| {
            let out = rt.call(
                snp_plugin_abi::export::PROTOCOL_UI,
                &[Val::I32(proto_idx as i32), Val::I64(session as i64)],
            )?;
            rt.take_json(out.first().unwrap_or(&Val::I32(0)))
        })
        .ok()
    }

    pub fn event(&mut self, plugin: &str, protocol: &str, session: u64, event: &Value) {
        let Some(proto_idx) = self.protocol_index(plugin, protocol) else {
            return;
        };
        let json = event.to_string();
        let _ = self.with_runtime(plugin, |rt| {
            rt.store.data_mut().current = Some((plugin.to_owned(), protocol.to_owned()));
            let ptr = rt.write(json.as_bytes())?;
            let res = rt.call(
                snp_plugin_abi::export::PROTOCOL_EVENT,
                &[
                    Val::I32(proto_idx as i32),
                    Val::I64(session as i64),
                    Val::I32(ptr as i32),
                    Val::I32(json.len() as i32),
                ],
            );
            rt.free(ptr, json.len() as u32);
            res.map(|_| ())
        });
    }

    /// 工具类插件的界面：`ctx` 是宿主给插件的小上下文（语言、当前会话）。
    pub fn tool_ui(&mut self, plugin: &str, tool: &str, ctx: &Value) -> Option<Value> {
        let idx = self.tool_index(plugin, tool)? as u32;
        let ctx = ctx.to_string();
        self.with_runtime(plugin, |rt| {
            rt.store.data_mut().current = Some((plugin.to_owned(), tool.to_owned()));
            let ptr = rt.write(ctx.as_bytes())?;
            let out = rt.call(
                snp_plugin_abi::export::TOOL_UI,
                &[
                    Val::I32(idx as i32),
                    Val::I32(ptr as i32),
                    Val::I32(ctx.len() as i32),
                ],
            )?;
            rt.free(ptr, ctx.len() as u32);
            rt.take_json(out.first().unwrap_or(&Val::I32(0)))
        })
        .ok()
    }

    /// 把工具界面上的交互回传给插件。
    pub fn tool_event(&mut self, plugin: &str, tool: &str, ctx: &Value, event: &Value) {
        let Some(idx) = self.tool_index(plugin, tool) else {
            return;
        };
        let ctx = ctx.to_string();
        let json = event.to_string();
        let _ = self.with_runtime(plugin, |rt| {
            rt.store.data_mut().current = Some((plugin.to_owned(), tool.to_owned()));
            let ctx_ptr = rt.write(ctx.as_bytes())?;
            let ptr = rt.write(json.as_bytes())?;
            let res = rt.call(
                snp_plugin_abi::export::TOOL_EVENT,
                &[
                    Val::I32(idx as i32),
                    Val::I32(ctx_ptr as i32),
                    Val::I32(ctx.len() as i32),
                    Val::I32(ptr as i32),
                    Val::I32(json.len() as i32),
                ],
            );
            rt.free(ctx_ptr, ctx.len() as u32);
            rt.free(ptr, json.len() as u32);
            res.map(|_| ())
        });
    }

    /// 取出插件在一次调用中产生的动作。
    pub fn take_out(&mut self) -> Vec<PluginOut> {
        let mut out = Vec::new();
        for plugin in &mut self.plugins {
            if let Some(rt) = &mut plugin.runtime {
                let mut items = std::mem::take(&mut rt.store.data_mut().out);
                out.append(&mut items);
            }
        }
        out
    }

    pub fn set_enabled(&mut self, plugin_id: &str, enabled: bool) {
        if let Some(p) = self.plugins.iter_mut().find(|p| p.manifest.id == plugin_id) {
            p.enabled = enabled;
        }
    }
}

impl Runtime {
    fn call(&mut self, name: &str, params: &[Val]) -> Result<Vec<Val>, String> {
        let func = self
            .instance
            .get_func(&mut self.store, name)
            .ok_or_else(|| format!("插件缺少导出 {name}"))?;
        let results_len = func.ty(&self.store).results().len();
        let mut results = vec![Val::I32(0); results_len];
        let _ = self.store.set_fuel(FUEL_PER_CALL);
        func.call(&mut self.store, params, &mut results)
            .map_err(|e| format!("{name}: {e}"))?;
        Ok(results)
    }

    fn memory(&mut self) -> Result<Memory, String> {
        self.instance
            .get_memory(&mut self.store, "memory")
            .ok_or_else(|| "插件缺少 memory 导出".to_owned())
    }

    fn write(&mut self, bytes: &[u8]) -> Result<u32, String> {
        let len = bytes.len().min(i32::MAX as usize);
        let ptr = self.call("snp_alloc", &[Val::I32(len as i32)])?[0].unwrap_i32() as u32;
        let memory = self.memory()?;
        memory
            .write(&mut self.store, ptr as usize, bytes)
            .map_err(|e| format!("写入插件内存失败：{e}"))?;
        Ok(ptr)
    }

    fn read(&mut self, ptr: u32, len: u32) -> Result<Vec<u8>, String> {
        let memory = self.memory()?;
        let data = memory.data(&self.store);
        data.get(ptr as usize..(ptr as usize + len as usize))
            .map(|s| s.to_vec())
            .ok_or_else(|| "读取插件内存越界".to_owned())
    }

    fn free(&mut self, ptr: u32, len: u32) {
        let _ = self.call("snp_free", &[Val::I32(ptr as i32), Val::I32(len as i32)]);
    }

    fn take_json(&mut self, value: &Val) -> Result<Value, String> {
        let packed = value.unwrap_i64() as u64;
        let (ptr, len) = ((packed >> 32) as u32, packed as u32);
        if ptr == 0 || len == 0 {
            return Ok(Value::Null);
        }
        let bytes = self.read(ptr, len)?;
        self.free(ptr, len);
        serde_json::from_slice(&bytes).map_err(|e| format!("插件返回的不是合法 JSON：{e}"))
    }

    fn take_string(&mut self, value: &Val) -> Result<String, String> {
        let packed = value.unwrap_i64() as u64;
        let (ptr, len) = ((packed >> 32) as u32, packed as u32);
        if ptr == 0 || len == 0 {
            return Ok(String::new());
        }
        let bytes = self.read(ptr, len)?;
        self.free(ptr, len);
        String::from_utf8(bytes).map_err(|e| e.to_string())
    }
}

fn build_linker(engine: &Engine) -> Result<Linker<HostState>, String> {
    let mut linker = Linker::new(engine);
    linker
        .func_wrap(
            "snp",
            "log",
            |mut caller: Caller<'_, HostState>, level: i32, ptr: u32, len: u32| {
                let msg = mem_read(&mut caller, ptr, len);
                if let Some((plugin, _)) = caller.data().current.clone() {
                    caller.data_mut().out.push(PluginOut::Log {
                        plugin,
                        level,
                        message: String::from_utf8_lossy(&msg).into_owned(),
                    });
                }
            },
        )
        .map_err(|e| e.to_string())?;
    linker
        .func_wrap(
            "snp",
            "send",
            |mut caller: Caller<'_, HostState>, session: i64, ptr: u32, len: u32| {
                let data = mem_read(&mut caller, ptr, len);
                caller.data_mut().out.push(PluginOut::Send {
                    session: session as u64,
                    data,
                });
            },
        )
        .map_err(|e| e.to_string())?;
    linker
        .func_wrap("snp", "repaint", |_: Caller<'_, HostState>| {})
        .map_err(|e| e.to_string())?;
    linker
        .func_wrap(
            "snp",
            "fill_send",
            |mut caller: Caller<'_, HostState>, ptr: u32, len: u32| {
                let bytes = mem_read(&mut caller, ptr, len);
                caller.data_mut().out.push(PluginOut::FillSend {
                    text: String::from_utf8_lossy(&bytes).into_owned(),
                });
            },
        )
        .map_err(|e| e.to_string())?;
    linker
        .func_wrap("snp", "now_ms", |_: Caller<'_, HostState>| -> i64 {
            now_ms() as i64
        })
        .map_err(|e| e.to_string())?;
    linker
        .func_wrap(
            "snp",
            "save_config",
            |mut caller: Caller<'_, HostState>, session: i64, ptr: u32, len: u32| {
                let bytes = mem_read(&mut caller, ptr, len);
                let json = String::from_utf8_lossy(&bytes).into_owned();
                if let Some((plugin, protocol)) = caller.data().current.clone() {
                    caller.data_mut().out.push(PluginOut::SaveConfig {
                        plugin,
                        protocol,
                        session: session as u64,
                        json,
                    });
                }
            },
        )
        .map_err(|e| e.to_string())?;
    // 最小 WASI 支持：Rust std 的 HashMap 会用到 random_get，println 会用到 fd_write。
    // 只实现用得到的一小撮，插件不能读写文件/网络（保持沙箱）。
    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "random_get",
            |mut caller: Caller<'_, HostState>, ptr: u32, len: u32| -> i32 {
                let mut seed = now_ms()
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let mut buf = Vec::with_capacity(len as usize);
                for _ in 0..len {
                    seed = seed
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    buf.push((seed >> 33) as u8);
                }
                mem_write(&mut caller, ptr, &buf);
                0
            },
        )
        .map_err(|e| e.to_string())?;
    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "clock_time_get",
            |mut caller: Caller<'_, HostState>, _id: i32, _precision: i64, out: u32| -> i32 {
                let nanos = now_ms().wrapping_mul(1_000_000);
                mem_write(&mut caller, out, &nanos.to_le_bytes());
                0
            },
        )
        .map_err(|e| e.to_string())?;
    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "fd_write",
            |mut caller: Caller<'_, HostState>, _fd: i32, iovs: u32, n: i32, written: u32| -> i32 {
                let mut text = Vec::new();
                for i in 0..n.max(0) as usize {
                    let base = iovs as usize + i * 8;
                    let (ptr, len) = read_u32_pair(&mut caller, base);
                    text.extend(mem_read(&mut caller, ptr, len));
                }
                if let Some((plugin, _)) = caller.data().current.clone() {
                    caller.data_mut().out.push(PluginOut::Log {
                        plugin,
                        level: 0,
                        message: String::from_utf8_lossy(&text).trim_end().to_owned(),
                    });
                }
                mem_write(&mut caller, written, &(text.len() as u32).to_le_bytes());
                0
            },
        )
        .map_err(|e| e.to_string())?;
    for name in [
        "environ_sizes_get",
        "environ_get",
        "args_sizes_get",
        "args_get",
    ] {
        linker
            .func_wrap(
                "wasi_snapshot_preview1",
                name,
                |_: Caller<'_, HostState>, _a: u32, _b: u32| -> i32 { 0 },
            )
            .map_err(|e| e.to_string())?;
    }
    // 其余 WASI 调用一律给"成功但无效果"的实现：插件拿不到文件/网络能力。
    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "proc_exit",
            |_: Caller<'_, HostState>, _code: i32| {},
        )
        .map_err(|e| e.to_string())?;
    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "sched_yield",
            |_: Caller<'_, HostState>| -> i32 { 0 },
        )
        .map_err(|e| e.to_string())?;
    for name in ["fd_close", "fd_fdstat_get"] {
        linker
            .func_wrap(
                "wasi_snapshot_preview1",
                name,
                |_: Caller<'_, HostState>, _a: i32, _b: u32| -> i32 { 0 },
            )
            .map_err(|e| e.to_string())?;
    }
    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "fd_seek",
            |_: Caller<'_, HostState>, _fd: i32, _off: i64, _whence: i32, _out: u32| -> i32 { 0 },
        )
        .map_err(|e| e.to_string())?;
    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "fd_read",
            |_: Caller<'_, HostState>, _fd: i32, _iovs: u32, _n: i32, _read: u32| -> i32 { 0 },
        )
        .map_err(|e| e.to_string())?;
    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "clock_res_get",
            |mut caller: Caller<'_, HostState>, _id: i32, out: u32| -> i32 {
                mem_write(&mut caller, out, &1_000_000u64.to_le_bytes());
                0
            },
        )
        .map_err(|e| e.to_string())?;
    linker
        .func_wrap(
            "wasi_snapshot_preview1",
            "poll_oneoff",
            |mut caller: Caller<'_, HostState>, _in: u32, _out: u32, n: u32, nevents: u32| -> i32 {
                mem_write(&mut caller, nevents, &0u32.to_le_bytes());
                let _ = n;
                0
            },
        )
        .map_err(|e| e.to_string())?;
    Ok(linker)
}

fn read_u32_pair(caller: &mut Caller<'_, HostState>, offset: usize) -> (u32, u32) {
    let Some(Extern::Memory(memory)) = caller.get_export("memory") else {
        return (0, 0);
    };
    let data = memory.data(&*caller);
    let get = |i: usize| -> u32 {
        data.get(i..i + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .unwrap_or(0)
    };
    (get(offset), get(offset + 4))
}

fn mem_write(caller: &mut Caller<'_, HostState>, ptr: u32, bytes: &[u8]) {
    let Some(Extern::Memory(memory)) = caller.get_export("memory") else {
        return;
    };
    let _ = memory.write(caller, ptr as usize, bytes);
}

fn mem_read(caller: &mut Caller<'_, HostState>, ptr: u32, len: u32) -> Vec<u8> {
    let Some(Extern::Memory(memory)) = caller.get_export("memory") else {
        return Vec::new();
    };
    memory
        .data(&*caller)
        .get(ptr as usize..(ptr as usize + len as usize))
        .map(|s| s.to_vec())
        .unwrap_or_default()
}

fn read_manifest(path: &Path) -> Result<Manifest, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub fn now_ms() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// 简单的 tick 节流（默认 50ms）。
pub struct TickClock {
    last: Option<std::time::Instant>,
    interval: std::time::Duration,
}

impl Default for TickClock {
    fn default() -> Self {
        Self {
            last: None,
            interval: std::time::Duration::from_millis(50),
        }
    }
}

impl TickClock {
    pub fn due(&mut self) -> bool {
        if self
            .last
            .map(|t| t.elapsed() >= self.interval)
            .unwrap_or(true)
        {
            self.last = Some(std::time::Instant::now());
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sha256_of_empty() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    /// `tools/ci/package_plugins.py` 打出来的 zip 能被安装并加载。
    #[test]
    fn packaged_zip_loads() {
        let zip = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("dist-plugins/modbus_sim-0.1.0.zip");
        if !zip.exists() {
            eprintln!(
                "skip: {} 不存在（先运行 tools/ci/package_plugins.py）",
                zip.display()
            );
            return;
        }
        let root = std::env::temp_dir().join(format!("snp_pkg_{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let bytes = std::fs::read(&zip).unwrap();
        let manifest = crate::plugin::install::install_zip(&bytes, &root).unwrap();
        assert_eq!(manifest.id, "modbus_sim");
        assert_eq!(manifest.api, snp_plugin_abi::ABI_VERSION);

        let mut manager = PluginManager::new(root.clone());
        manager.reload(&[]);
        assert!(manager.plugins[0].enabled, "{:?}", manager.plugins[0].error);
        assert_eq!(manager.protocols().len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    fn crc16(data: &[u8]) -> u16 {
        let mut crc: u16 = 0xFFFF;
        for &b in data {
            crc ^= b as u16;
            for _ in 0..8 {
                if crc & 1 != 0 {
                    crc = (crc >> 1) ^ 0xA001;
                } else {
                    crc >>= 1;
                }
            }
        }
        crc
    }

    /// 用真实编译出来的 modbus_sim.wasm 跑一遍：加载 → 注册 → 绑定 → 收帧 → 应答。
    /// 需要先 `cargo build -p modbus_sim --target wasm32-wasip1 --release`；
    /// 没有构建时自动跳过，避免普通 `cargo test` 依赖 wasm 工具链。
    #[test]
    fn modbus_sim_end_to_end() {
        let wasm = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target/wasm32-wasip1/release/modbus_sim.wasm");
        if !wasm.exists() {
            eprintln!("skip: {} 不存在", wasm.display());
            return;
        }
        let dir = std::env::temp_dir().join(format!("snp_test_{}", std::process::id()));
        let plugin_dir = dir.join("modbus_sim");
        std::fs::create_dir_all(&plugin_dir).unwrap();
        std::fs::copy(&wasm, plugin_dir.join("plugin.wasm")).unwrap();
        std::fs::write(
            plugin_dir.join("manifest.json"),
            r#"{"schema":1,"id":"modbus_sim","version":"0.1.0","api":1,"name_zh":"Modbus","name_en":"Modbus","wasm":"plugin.wasm"}"#,
        )
        .unwrap();

        let mut manager = PluginManager::new(dir.clone());
        manager.reload(&[]);
        assert_eq!(manager.plugins.len(), 1, "{:?}", manager.plugins[0].error);
        assert!(manager.plugins[0].enabled, "{:?}", manager.plugins[0].error);
        let protocols = manager.protocols();
        assert_eq!(protocols.len(), 1);
        assert_eq!(protocols[0].1.id, "modbus");

        let key = 42;
        manager
            .attach(
                "modbus_sim",
                "modbus",
                key,
                "serial",
                &serde_json::Value::Null,
            )
            .unwrap();
        let _ = manager.take_out();

        // FC03 读 2 个保持寄存器（空点表 → 返回 0，不报异常）
        let mut frame = vec![0x01, 0x03, 0x00, 0x00, 0x00, 0x02];
        let crc = crc16(&frame);
        frame.extend_from_slice(&crc.to_le_bytes());
        manager.rx("modbus_sim", "modbus", key, &frame, None);

        let out = manager.take_out();
        let reply = out.iter().find_map(|o| match o {
            PluginOut::Send { data, .. } => Some(data.clone()),
            _ => None,
        });
        let reply = reply.expect("插件应答应答帧");
        assert_eq!(&reply[..3], &[0x01, 0x03, 0x04]);
        assert_eq!(&reply[3..7], &[0x00, 0x00, 0x00, 0x00]);
        assert_eq!(reply.len(), 9);
        let crc = crc16(&reply[..reply.len() - 2]);
        assert_eq!(&reply[reply.len() - 2..], &crc.to_le_bytes());

        // 界面：空点表 + 「新增点」按钮，没有页签
        let ui = manager.ui("modbus_sim", "modbus", key).unwrap();
        let flat = serde_json::to_string(&ui).unwrap();
        assert!(!flat.contains("\"tabs\""), "v3 不再有页签");
        assert!(flat.contains("pt_add"), "应有新增点按钮");
        assert!(flat.contains("还没有点位"), "空表应有提示");

        // 通过界面新增一个 U16 点位（液位 → 保持寄存器 0）
        manager.event(
            "modbus_sim",
            "modbus",
            key,
            &json!({ "id": "pt_add", "kind": "click" }),
        );
        let ui = manager.ui("modbus_sim", "modbus", key).unwrap();
        let flat = serde_json::to_string(&ui).unwrap();
        assert!(flat.contains("\"modal\""), "点位编辑应弹框：{flat}");
        assert!(flat.contains("pe_name"), "弹框里应有名称输入");
        for ev in [
            json!({ "id": "pe_name", "kind": "text", "value": "液位" }),
            json!({ "id": "pe_addr", "kind": "text", "value": "0" }),
            json!({ "id": "pe_save", "kind": "click" }),
        ] {
            manager.event("modbus_sim", "modbus", key, &ev);
        }
        let ui = manager.ui("modbus_sim", "modbus", key).unwrap();
        let flat = serde_json::to_string(&ui).unwrap();
        assert!(flat.contains("液位"), "保存后应出现点位卡片");
        assert!(flat.contains("\"card\""), "点位用卡片展示");
        assert!(!flat.contains("\"modal\""), "保存后弹框应关闭");

        // 写单寄存器 → 再读回来
        let mut write = vec![0x01, 0x06, 0x00, 0x00, 0x12, 0x34];
        let crc = crc16(&write);
        write.extend_from_slice(&crc.to_le_bytes());
        manager.rx("modbus_sim", "modbus", key, &write, None);
        let echoed = manager
            .take_out()
            .into_iter()
            .find_map(|o| match o {
                PluginOut::Send { data, .. } => Some(data),
                _ => None,
            })
            .expect("FC06 应回显");
        assert_eq!(echoed[..6], write[..6]);

        manager.rx("modbus_sim", "modbus", key, &frame, None);
        let read_back = manager
            .take_out()
            .into_iter()
            .find_map(|o| match o {
                PluginOut::Send { data, .. } => Some(data),
                _ => None,
            })
            .expect("写后读应答应答");
        assert_eq!(&read_back[3..5], &[0x12, 0x34]);

        // 未定义地址读回 0（v3 的取舍：地址表是稀疏的，不报异常）
        let mut spare = vec![0x01, 0x03, 0x00, 0x63, 0x00, 0x01];
        let crc = crc16(&spare);
        spare.extend_from_slice(&crc.to_le_bytes());
        manager.rx("modbus_sim", "modbus", key, &spare, None);
        let zeros = manager
            .take_out()
            .into_iter()
            .find_map(|o| match o {
                PluginOut::Send { data, .. } => Some(data),
                _ => None,
            })
            .expect("未定义地址也应应答");
        assert_eq!(&zeros[..3], &[0x01, 0x03, 0x02]);
        assert_eq!(&zeros[3..5], &[0x00, 0x00]);

        // 数量为 0 → 异常码 03
        let mut bad = vec![0x01, 0x03, 0x00, 0x00, 0x00, 0x00];
        let crc = crc16(&bad);
        bad.extend_from_slice(&crc.to_le_bytes());
        manager.rx("modbus_sim", "modbus", key, &bad, None);
        let exc = manager
            .take_out()
            .into_iter()
            .find_map(|o| match o {
                PluginOut::Send { data, .. } => Some(data),
                _ => None,
            })
            .expect("数量非法应答应异常帧");
        assert_eq!(&exc[..3], &[0x01, 0x83, 0x03]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 工具类插件：注册工具 → 渲染界面 → 点按钮填发送区。
    #[test]
    fn tool_plugin_end_to_end() {
        let wasm = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target/wasm32-wasip1/release/checks.wasm");
        if !wasm.exists() {
            eprintln!("skip: {} 不存在", wasm.display());
            return;
        }
        let dir = std::env::temp_dir().join(format!("snp_tool_test_{}", std::process::id()));
        let plugin_dir = dir.join("checks");
        std::fs::create_dir_all(&plugin_dir).unwrap();
        std::fs::copy(&wasm, plugin_dir.join("plugin.wasm")).unwrap();
        std::fs::write(
            plugin_dir.join("manifest.json"),
            r#"{"schema":1,"id":"checks","version":"0.1.0","api":1,"name_zh":"校验工具","name_en":"Checks","wasm":"plugin.wasm"}"#,
        )
        .unwrap();

        let mut manager = PluginManager::new(dir.clone());
        manager.reload(&[]);
        assert_eq!(manager.plugins.len(), 1, "{:?}", manager.plugins[0].error);
        let tools = manager.tools();
        assert_eq!(tools.len(), 2, "一个插件可以注册多个工具");
        assert!(tools.iter().any(|(p, t)| *p == "checks" && t.id == "crc"));
        assert!(
            tools
                .iter()
                .any(|(p, t)| *p == "checks" && t.id == "checksum")
        );

        let ctx = serde_json::json!({"lang": "zh", "session": serde_json::Value::Null});
        let ui = manager.tool_ui("checks", "crc", &ctx).unwrap();
        let text = ui.to_string();
        assert!(text.contains("CRC-16/MODBUS"), "下拉里应有 CRC 预设");
        assert!(text.contains("text_area"), "输入框应是多行文本");

        // 空输入时 CRC-16/MODBUS = FFFF，点「填入发送区」
        manager.tool_event(
            "checks",
            "crc",
            &ctx,
            &serde_json::json!({"id": "fill", "kind": "click"}),
        );
        let out = manager.take_out();
        let filled = out.iter().find_map(|o| match o {
            PluginOut::FillSend { text } => Some(text.clone()),
            _ => None,
        });
        assert_eq!(filled.as_deref(), Some("FFFF"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
