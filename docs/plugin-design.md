# 插件机制设计方案 v2（运行时加载）

> 状态：**方案评审中（未实现）** · 取代 v1 的"编译期内置插件"方案
>
> v1 的问题：插件必须随宿主重新编译，没有生态价值。v2 改为**运行时加载动态库**：
> 在线安装 → 落盘 → 重启（或立即）加载，与 Python 原版"放个插件包进去就能用"一致。

## 1. 结论先说

**能，做得到在线安装 + 重启生效**，方案是：

- 插件 = 一个 zip 包（`manifest.json` + 平台动态库 `.dll/.so/.dylib`），
  安装到 `%USERPROFILE%\.serial_net_tool\plugins\<id>\`；
- 宿主启动时扫描目录，用 `libloading` 加载，读取插件导出的 C ABI 入口；
- 插件通过一组**宿主回调**注册会话类型 / 协议 / 工具页，通过**声明式界面协议**
  （JSON 描述，宿主用 egui 渲染）提供配置表单和面板；
- 在线安装 = 拉插件目录索引 → 下载 zip → 校验 sha256 → 解压 → 提示重启。

**唯一绕不开的限制**：插件的界面不能直接调用 egui。Rust 没有稳定 ABI，egui 的
`Ui`/`Context` 跨 dylib 传递没有任何兼容保证，宿主升个 egui 版本、换个编译器，
插件就会随机崩溃。所以界面必须"插件描述、宿主渲染"——这也是 JetBrains / VS Code /
Zed 这类产品的共同做法。

影响：插件能画表格、表单、按钮、日志、状态这些（Modbus 寄存器表、水表值面板都够用），
但**不能**自己塞一个任意自绘的控件。真需要特殊控件时，由宿主补一种新的描述类型。

### 1.1 三种运行方式怎么选

| 方式 | 插件作者写什么 | 能力 | 安全/稳定性 | 工作量 |
|---|---|---|---|---|
| **原生动态库**（本方案） | Rust（或任何能导出 C ABI 的语言） | 全部：**新增传输类型**、任意 crates、高性能 | 无沙箱；插件崩溃可能带走宿主 | 中 |
| 内嵌脚本（Lua / Rhai） | 脚本文件，不用编译 | 协议/设备模拟/工具页；I/O 用宿主原语 | 内存安全、可限流，不会段错误 | 中 |
| WASM（wasmtime） | 编成 .wasm | 协议/设备模拟/工具页；不能直接开 socket | 强隔离，可跨平台单包 | 较高 |

选原生动态库的原因：你要的"插件提供新的会话类型"里，最难的是**新传输**
（WebSocket、CAN、BLE、命名管道），只有原生代码能自己开 socket / 调系统 API；
脚本和 WASM 都只能组合宿主已经提供的 I/O 原语。

三者可以共存：包格式、安装器、JSON 界面协议、宿主注册表都是同一套，
以后要加脚本/WASM 后端只是多一个 `PluginBackend` 实现，插件包和 UI 不用改。
如果后面觉得"给同事写个水表模拟器还得装 Rust 工具链"太重，再上脚本后端即可。

## 2. 架构

```
                 ┌──────────────── 宿主 serial_net_tool.exe ────────────────┐
 在线插件目录 ──▶ │ 插件管理 UI（安装/更新/卸载/启停）                        │
 (index.json)     │   │                                                     │
                 │   ├─ PluginLoader（libloading / manifest / 版本校验）    │
                 │   │      │                                              │
  plugins/<id>/ ─▶│   │      └─ 插件实例 ── 注册 ──┬ ChannelProvider        │
   manifest.json │   │                          ├ Protocol                │
   xxx.dll       │   │                          └ Tool                    │
                 │   └─ PluginHost：转发 RX/TX/Tick/UI，panic 隔离          │
                 │ 界面协议：插件返回 JSON UI 树 → 宿主 egui 渲染 → 事件回传 │
                 └─────────────────────────────────────────────────────────┘
        ▲ C ABI（版本化）                     ▲ 插件自带的网络/串口库
   插件是独立编译产物，不依赖宿主源码      插件和宿主只在 ABI 上耦合
```

三层职责：

| 层 | 谁做 | 内容 |
|---|---|---|
| ABI | 插件导出 | 入口函数、元信息、生命周期、注册回调 |
| 协议/业务 | 插件 | 帧解析、设备模型、会话收发（插件自己用 `serialport`/`std::net`） |
| 界面 | 宿主 | 按插件给的 JSON 树渲染 egui，把点击/输入事件回传给插件 |

## 3. 插件包与安装

### 3.1 包结构

```
water_meter-1.0.0.zip
├── manifest.json
├── icon.svg
├── windows-x86_64/water_meter.dll
└── linux-x86_64/water_meter.so        # 可选，按平台打包
```

安装目录（跟随现有配置目录，便携）：

```
%USERPROFILE%\.serial_net_tool\plugins\
└── water_meter\
    ├── manifest.json
    ├── icon.svg
    ├── windows-x86_64\water_meter.dll
    └── (运行期生成的 config.json / 数据文件)
```

### 3.2 manifest.json

```json
{
  "schema": 1,
  "id": "water_meter",
  "name": { "zh": "水表模拟设备", "en": "Water Meter Simulator" },
  "version": "1.0.0",
  "api": 1,
  "min_host": "0.2.0",
  "authors": ["attach"],
  "description": {
    "zh": "按 CJ/T 188 应答读表，可注入报警与阀门动作",
    "en": "CJ/T 188 meter simulator with alarms and valve control"
  },
  "entry": "snp_plugin_entry",
  "platforms": {
    "windows-x86_64": { "lib": "windows-x86_64/water_meter.dll", "sha256": "…" },
    "linux-x86_64":  { "lib": "linux-x86_64/water_meter.so",  "sha256": "…" }
  }
}
```

- `api`：ABI 主版本；宿主只加载 `api == 宿主 ABI` 的插件（见 §7）；
- `min_host`：最低宿主版本，给未来"新字段"用；
- `sha256`：装载前校验，防止下载损坏或被替换；
- `entry`：导出符号名，默认 `snp_plugin_entry`。

### 3.3 在线安装流程

```
插件管理 → 在线插件
  1. GET  <catalog>/index.json          （目录索引，见下）
  2. 列出：名称/版本/描述/更新时间/是否已装/可更新
  3. 点击安装 → GET 下载 zip → 校验 sha256/大小
  4. 解压到 plugins/<id>.tmp/ → 原子重命名 plugins/<id>/
  5. 标记"需要重启"（或提供"立即加载"，见 §3.6）
  6. 卸载：标记删除 → 重启后删目录（已加载的 dll 不能在 Windows 上删除）
```

目录索引格式（静态 JSON，放 GitHub Releases / 任意静态站点 / 内网服务器）：

```json
{
  "schema": 1,
  "api": 1,
  "plugins": [
    {
      "id": "water_meter",
      "name": { "zh": "水表模拟设备", "en": "Water Meter Simulator" },
      "version": "1.0.0",
      "api": 1,
      "description": { "zh": "…", "en": "…" },
      "download": "https://…/water_meter-1.0.0.zip",
      "sha256": "…",
      "size": 182734,
      "updated": "2026-12-01"
    }
  ]
}
```

索引地址可在设置里改（默认指向项目仓库的 releases 路径），也支持"从文件安装 zip"离线安装。

### 3.4 更新与卸载

- 更新：检查版本 → 下载 → 解压到 `.tmp` → 重启时用 `.tmp` 替换（Windows 上运行中的
  dll 不能覆盖，必须走"退出时替换/启动时替换"）；
- 卸载：删除标记写入 `plugins/.trash/<id>`，下次启动清理；
- 禁用：`config["disabled_plugins"]` 已有字段，直接复用，禁用只影响加载，不删文件。

### 3.5 版本兼容

- `api` 是**整数主版本**，只做加法：宿主 `api=2` 时能加载 `api=2` 的插件；
  老 `api=1` 插件在 v2 宿主里**不加载**（宁可提示升级，也不冒结构体尺寸不一致的风险）；
- manifest 里可选字段宿主忽略未知键（JSON，天然向后兼容）；
- 插件侧用同一份 `snp-plugin-abi` crate（随项目发布），版本号即 ABI 版本。

### 3.6 立即加载还是重启

- **新装**：可以直接 `dlopen` 并注册，不用重启（用户立刻能用）；
- **更新/卸载**：必须重启（Windows 不允许删除/覆盖已映射的 dll，Rust 也无法安全卸载
  带线程的库）；
- 插件管理里统一显示"重启后生效"的角标，避免误解。

## 4. ABI 设计

### 4.1 插件导出

```rust
// snp-plugin-abi/src/lib.rs（宿主与插件共用）
pub const ABI_VERSION: u32 = 1;

/// FFI 字符串/字节切片。不要用 Rust 元组（(ptr, len) 的内存布局没有保证）。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Slice { pub ptr: *const u8, pub len: usize }

/// 宿主提供的输出缓冲区：插件写入后回填 len，容量不足时返回所需长度，宿主换大缓冲重调。
#[repr(C)]
pub struct Buf { pub ptr: *mut u8, pub cap: usize, pub len: usize }

#[repr(C)]
pub struct PluginDesc {
    pub abi: u32,
    pub id: Slice,
    pub name_zh: Slice,
    pub name_en: Slice,
    pub version: Slice,

    /// 宿主启动时调用一次：插件拿到宿主回调表，注册自己的扩展。
    pub create: unsafe extern "C" fn(host: *const HostApi, out: *mut *mut PluginInstance) -> i32,
    /// 宿主退出 / 禁用插件时调用。
    pub destroy: unsafe extern "C" fn(*mut PluginInstance),
    /// 插件级界面（插件管理里的详情/全局设置，可空）。
    pub ui: Option<unsafe extern "C" fn(*mut PluginInstance, req: Slice, out: *mut Buf) -> i32>,
    /// 宿主回传界面事件（JSON）。
    pub event: Option<unsafe extern "C" fn(*mut PluginInstance, ev: Slice)>,
}

#[no_mangle]
pub extern "C" fn snp_plugin_entry() -> *const PluginDesc;
```

### 4.2 宿主回调表

```rust
#[repr(C)]
pub struct HostApi {
    pub abi: u32,
    pub host_version: Slice,
    pub user: *mut c_void,                 // 宿主上下文，回调首参

    // 日志 / 重绘
    pub log: unsafe extern "C" fn(user: *mut c_void, level: u32, msg: Slice),
    pub repaint: unsafe extern "C" fn(user: *mut c_void),

    // 打开文件、弹提示（可选）
    pub pick_file: unsafe extern "C" fn(user: *mut c_void, filter: Slice, out: *mut Buf) -> i32,

    // 注册扩展（见 4.3）
    pub register_channel: unsafe extern "C" fn(user, desc: *const ChannelDesc) -> u32,
    pub register_protocol: unsafe extern "C" fn(user, desc: *const ProtocolDesc) -> u32,
    pub register_tool: unsafe extern "C" fn(user, desc: *const ToolDesc) -> u32,

    // 会话（插件作为通道/协议时的运行时）
    pub emit_data: unsafe extern "C" fn(user, session: u64, data: Slice, peer: Slice),
    pub emit_status: unsafe extern "C" fn(user, session: u64, status: u32, msg: Slice),
    pub set_timer: unsafe extern "C" fn(user, session: u64, interval_ms: u32),
    pub save_config: unsafe extern "C" fn(user, session: u64, json: Slice),
}
```

规则：

- **字符串/字节数组一律 `Slice`**，UTF-8，宿主调用期间有效、不跨调用保存；
- **宿主不释放插件内存、插件不释放宿主内存**；需要返回数据的接口统一用 `Buf`
  （宿主给缓冲区，插件写入并回填 `len`；容量不足返回负数，宿主换更大缓冲区再调）；
- 所有回调允许从插件自己的线程调用（`emit_data` 等内部转发到会话队列）；
  `register_*` 只在 `create` 期间允许；
- Windows 下宿主用 `AddDllDirectory(plugins/<id>)` 再加载，保证插件自带的依赖 dll
  能被找到；插件应尽量静态链接依赖。

### 4.3 三个扩展点的 vtable

```rust
#[repr(C)]
pub struct ChannelDesc {
    pub id: Slice,                      // "websocket"
    pub name_zh: Slice,
    pub name_en: Slice,
    pub icon_svg: Slice,
    pub open: unsafe extern "C" fn(user, session: u64, cfg: Slice) -> i32,
    pub send: unsafe extern "C" fn(user, session: u64, data: Slice),
    pub close: unsafe extern "C" fn(user, session: u64),
    pub config_ui: unsafe extern "C" fn(user, cfg: Slice, out: *mut Buf) -> i32,
}

#[repr(C)]
pub struct ProtocolDesc {
    pub id: Slice,
    pub name_zh: Slice,
    pub name_en: Slice,
    pub icon_svg: Slice,
    /// 允许挂载的通道类型（JSON 数组；空 = 任意）
    pub kinds_json: Slice,
    pub attach: unsafe extern "C" fn(user, session: u64, cfg: Slice) -> i32,
    pub detach: unsafe extern "C" fn(user, session: u64),
    pub on_rx: unsafe extern "C" fn(user, session: u64, data: Slice, peer: Slice),
    pub on_tx: unsafe extern "C" fn(user, session: u64, data: Slice),
    pub tick: unsafe extern "C" fn(user, session: u64, now_ms: u64),
    pub save: unsafe extern "C" fn(user, session: u64, out: *mut Buf) -> i32,
    pub ui: unsafe extern "C" fn(user, session: u64, out: *mut Buf) -> i32,
    pub on_event: unsafe extern "C" fn(user, session: u64, ev: Slice),
}

#[repr(C)]
pub struct ToolDesc { /* 同上：id/name/icon/ui/on_event */ }
```

> 会话句柄 `session: u64` 由宿主分配，插件只当作 key 用；插件自己的运行时状态
> 存在自己的 map 里（`HashMap<u64, State>`），不跨 FFI 传 trait object。

### 4.4 一次典型调用

```
宿主                          插件
 │ 扫描 plugins/ → dlopen      │
 │ snp_plugin_entry() ───────▶ │ 返回 PluginDesc（静态数据）
 │ create(&HostApi) ─────────▶ │ 插件保存 host 指针，register_protocol(...)
 │                             │ 宿主记录 ProtocolDesc + user 指针
 │ 用户打开会话，attach ──────▶ │ attach(session, cfg)
 │ 收到串口数据 on_rx ────────▶ │ 解析请求，host.emit_data(session, 应答)
 │ 每 40ms tick ──────────────▶ │ 推进模拟器
 │ 打开面板 ui() ─────────────▶ │ 返回 JSON UI 树
 │ 用户点按钮 → on_event ─────▶ │ 改状态，repaint
 │ 宿主退出 destroy() ────────▶ │ 释放线程/资源
```

## 5. 界面协议（声明式）

插件不碰 egui：每个面板/配置表单返回一棵 JSON 树，宿主渲染并把事件回传。

### 5.1 节点类型（第一版够用）

```json
{"type":"vstack","children":[
  {"type":"hstack","children":[
    {"type":"label","text":"从站地址"},
    {"type":"number","id":"unit_id","value":1,"min":1,"max":247}
  ]},
  {"type":"table","id":"regs",
   "columns":["名称","地址","类型","值"],
   "rows":[[{"text":"瞬时流量"},{"number":0},{"text":"uint16"},{"text":"12.5","editable":true}]],
   "can_add":true,"can_remove":true},
  {"type":"button","id":"apply","text":"应用","style":"primary"}
]}
```

第一版节点：`vstack` `hstack` `label` `button` `checkbox` `text_edit` `number`
`combo` `separator` `table` `log` `status`（图标/颜色）。后续按需加 `tabs` `chart`
`progress` `image`。

### 5.2 事件回传

```json
{"id":"unit_id","kind":"number","value":2}
{"id":"regs","kind":"table_edit","row":3,"col":3,"value":"13"}
{"id":"apply","kind":"click"}
```

- 控件 `id` 由插件保证同一面板内唯一且稳定（宿主用它保存焦点/编辑状态）；
- 宿主每帧只在面板可见时请求 `ui()`，插件可以缓存树、只在状态变化时重建；
- 表格编辑直接回传行列和值，插件自己写回数据模型。

### 5.3 配置表单

通道插件的配置表单同样返回 JSON 树，宿主把它嵌进现有配置弹框（和内置类型同一套
外观、同样的 1–5 列响应式布局、"保存并连接"流程），校验错误用
`{"type":"error","text":"端口不能为空"}` 节点表达。

## 6. 会话类型与协议

- **新会话类型**：插件自己负责 I/O（自带 `serialport` / `tokio` / `tungstenite`），
  通过 `emit_data/emit_status` 上报，宿主负责日志、统计、收发区、配置弹框；
  宿主调 `send/close`，插件把数据写出去。`ChannelKind` 改为字符串标识（见 §8）。
- **协议扩展**：宿主把会话的 RX/TX/Tick 转发给插件，插件用 `emit_data` 注入应答，
  走和手动发送同一条路径（日志标 TX、统计计入）。绑定关系存会话顶层 `plugins`
  （和 v1 一致，`cfg` 会被 Python 版重建，顶层键才能保留）。
- **工具页**：`ToolDesc` 注册，工具面板列出，同样用 JSON UI。

线程：插件的回调都在宿主 UI 线程调用，禁止阻塞；插件要异步就自己开线程，
用 `emit_data`（线程安全）回传，`repaint()` 唤醒界面。

## 7. 安全、隔离与崩溃

在线安装的是**原生代码**，等于给了本机权限，这点必须明说：

- 安装前弹确认（来源、sha256、作者），来源不是官方目录时给"未验证"标记；
- 后续可加 ed25519 签名校验（manifest 里带 `signature`，公钥内置于宿主）；
- **panic 隔离**：SDK 在每个导出函数内部 `catch_unwind`（插件须以 `panic=unwind` 编译），
  把 panic 转成错误码返回，宿主收到后禁用该插件并提示。注意：panic **不能**跨 `extern "C"`
  边界展开（会直接 abort），所以必须在插件内部拦，不能只靠宿主侧包一层；
- **崩溃兜底**：加载插件前写 `.loading` 标记（记录当前插件 id），正常退出清除；
  下次启动发现残留标记 → 自动禁用该插件并在状态栏提示"上次因插件崩溃退出"；
- 段错误/abort 无法在进程内隔离，这是原生插件的固有代价。想要强隔离只能等 §12 的 WASM 后端。

## 8. 宿主侧改造

| 文件 | 改动 |
|---|---|
| 新增 `src/plugin/` | `loader.rs`（libloading/manifest）、`host.rs`（回调表、注册表）、`ui_bridge.rs`（JSON UI 渲染 + 事件）、`manager.rs`（安装/更新/卸载） |
| `Cargo.toml` | 加 `libloading`、`zip`、`ureq`（或 `reqwest` blocking）、`sha2` |
| `src/model.rs` | `ChannelKind` 从枚举改成字符串 newtype（保持 `Copy`，77 处引用机械替换） |
| `src/ui/dialogs.rs` | 新建会话类型列表、插件管理（在线/已装/更新/卸载）来自注册表 |
| `src/ui/config_form.rs` | 增加"插件配置表单"分支（渲染 JSON 树） |
| `src/ui/state.rs` | attach/detach 协议、RX/TX/tick 分发、保存插件配置 |
| `src/ui/mod.rs` | 会话头部插件按钮、协议面板窗口（宿主 `egui::Window` + JSON UI） |
| `src/ui/tools_panel.rs` | 页面列表加插件页 |

## 9. 目录结构

```
src/plugin/                 # 宿主：加载器 + 回调 + UI 桥 + 管理器
crates/snp-plugin-abi/      # ABI 定义（宿主与插件共用，零业务依赖）
crates/snp-plugin-sdk/      # 插件开发 SDK：JSON UI builder、HostApi 封装、测试夹具
plugins-examples/modbus/    # 示例插件工程（独立 workspace 或独立仓库）
plugins-examples/meter/
docs/plugin-design.md       # 本文档
docs/plugin-dev.md          # 插件开发指南（后续）
```

插件工程是**完全独立的 crate**，只依赖 `snp-plugin-sdk`（不依赖宿主源码）：

```toml
[lib]
crate-type = ["cdylib"]
[dependencies]
snp-plugin-sdk = { git = "…" }   # 或从项目 releases 下载
```

```rust
struct ModbusPlugin { /* 状态 */ }

impl snp_plugin_sdk::Plugin for ModbusPlugin {
    fn register(&mut self, host: &mut Host) {
        host.protocol(ProtocolDef::new("modbus", "Modbus 主从站", "Modbus Master/Slave")
            .kinds(&["serial", "tcp_client", "tcp_server"]))
            .on_rx(|state, session, frame, host| { /* 解析并应答 */ })
            .ui(|state, session, ui| { /* 构建 JSON UI 树 */ });
    }
}

snp_plugin_sdk::export_plugin!(ModbusPlugin);
```

打包流程（插件作者侧）：

```bash
cargo new --lib water_meter          # 加 crate-type = ["cdylib"]
cargo build --release                # 产出 water_meter.dll
# 目录结构：manifest.json + icon.svg + windows-x86_64/water_meter.dll
# 打成 zip → 上传到插件目录索引的 download 地址
```

宿主侧不需要重新编译；安装后重启（或立即）加载。

## 10. 首批插件

### 10.1 Modbus 主/从站

- 协议插件，支持串口 / TCP 客户端 / TCP 服务端；
- RTU（CRC16）/ ASCII / MBAP；从站寄存器表（线圈、离散输入、保持、输入；uint16/int16/
  uint32_be/le/int32/float32），主站轮询表 + 超时/异常码；
- UI：寄存器表（可编辑）+ 轮询表 + 状态行；
- 移植 Python `plugins/modbus_tool`（engine 419 / frame 322 / register_map 228 行）。

### 10.2 水表模拟设备

- 协议插件 + 模板（"串口 + 水表模拟"）；
- 设备档案（表号/地址/口径/单位/协议）+ 值模型（瞬时/累计流量、压力、阀门、电池、报警）；
- 应答读表、可选周期主动上报、故障注入；
- UI：值表格 + 事件按钮；
- 后续把"值 + 帧模板"抽成声明式设备描述（TOML），新表型零代码。

### 10.3 新会话类型样例

先做 **回环通道**（不依赖任何 I/O，验证 dlopen → 注册 → 打开 → 收发 → UI 全链路），
再做 WebSocket 作为正式样例（`tungstenite` 打进插件，验证"插件自带依赖"）。

## 11. 实施阶段

| 阶段 | 内容 | 产出 | 预估 |
|---|---|---|---|
| **R0** | ABI crate + loader + manifest + 本地 zip 安装 + 回环示例插件 | 能运行时加载一个真插件 | 3–4 天 |
| **R1** | JSON UI 桥（表单/表格/按钮/日志）+ 配置表单 + 协议面板 | 插件有完整界面 | 4–6 天 |
| **R2** | 在线目录 + 下载/校验/更新/卸载 + 崩溃兜底 + 插件管理界面 | 在线安装可用 | 2–3 天 |
| **R3** | Modbus 主/从站插件（移植 + UI） | 首个实用插件 | 4–6 天 |
| **R4** | 水表模拟插件 + 开发文档/模板工程 | IoT 模拟设备 | 3–5 天 |
| 可选 | WASM 后端（强隔离、跨平台单包） | 第三方/不可信插件 | 1–2 周 |

R0–R2 约两周多，之后每个插件按复杂度 3–6 天。

## 12. 备选后端：脚本 / WASM

两者和原生 dll 共用包格式、安装器、JSON 界面协议和宿主注册表，只是"执行插件逻辑"
的实现不同：

- **脚本（Lua 5.4 / Rhai）**：`mlua` 内嵌，插件包里放 `.lua` + manifest；宿主暴露
  `serial/tcp/udp/tls` 原语、定时器、JSON UI builder。优点：不用编译、不会段错误、
  安装包只有几十 KB、可以热重载；缺点：只能用宿主给的原语，性能低于原生。
  适合水表这类设备模拟器。
- **WASM（wasmtime/wasmi）**：插件编成 `.wasm`，强隔离、单包跨平台；宿主提供 host
  functions（UI、发送、日志、定时）。缺点：runtime 体积、插件不能自带原生 socket、SDK 另维护。

判断标准：插件需要"开新传输/用某个 Rust crate" → 原生 dll；
插件只是"按协议应答的模拟设备" → 脚本最划算。

## 13. 测试

- 加载器：正常/缺文件/api 不匹配/损坏 sha256/重复 id；
- 安装器：下载中断、版本更新、卸载后重启清理；
- UI 桥：JSON 树渲染、表格编辑事件、非法节点降级；
- 协议：回环插件喂帧断言应答；Modbus 从站读/写/异常码/CRC 错帧；
- 崩溃兜底：模拟加载崩溃后的 `.loading` 标记恢复；
- UI 冒烟：`tools/capture.ps1` + `click_client.ps1` 截插件面板。

## 14. 待确认

1. **界面协议**：接受"插件返回 JSON UI 树、宿主渲染"（不能自绘任意控件）？
   这是运行时插件唯一稳妥的做法。
2. **后端**：第一版只做原生 dll，还是同时做一个脚本后端（水表这类插件用脚本更划算）？
3. **在线目录地址**：先用 GitHub Releases 的静态 `index.json`，还是你有内网/服务器？
4. **首批插件**：先做 Modbus 主从站，还是水表模拟？
