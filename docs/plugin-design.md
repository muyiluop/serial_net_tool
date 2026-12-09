# 插件机制设计方案

> 状态：**方案评审中（未实现）** · 目标版本：v0.2
>
> 相关代码：`src/model.rs`（会话类型）、`src/channel/mod.rs`（通道线程）、
> `src/ui/params.rs` + `src/ui/config_form.rs`（配置表单）、`src/ui/tools_panel.rs`（工具页）、
> `src/ui/dialogs.rs`（插件管理）
>
> Python 原版参考：`plugins/modbus_tool`（engine 419 / frame 322 / panel 605 / register_map 228 行）、
> `plugins/plc_sim`（behavior 231 / panel 248 / plc_map 183 行）

## 1. 目标

插件要能提供三类能力，后续加功能不用改宿主核心：

1. **新会话类型**：新的连接方式（WebSocket、命名管道、CAN…），自带配置表单、图标、
   参数摘要、校验和收发线程。
2. **协议扩展**：不改会话类型，把协议引擎挂到已有会话上——Modbus 主/从站、
   水表模拟设备、后续 DL/T645 等。能收发、能定时、有自己的界面。
3. **工具页**：往右侧工具面板加一页（类 CRC 计算器、报文构造器）。

**非目标（第一期）**：插件市场、dylib 热加载、脚本沙箱、第三方二进制 ABI 兼容。

## 2. 现状盘点

| 位置 | 现状 | 对插件的阻碍 |
|---|---|---|
| `model.rs` `ChannelKind` | 封闭枚举，77 处引用、14 个文件 | 加一种类型要改十几处 match |
| `ui/params.rs` | 一个"大一统" `Params`，各 kind 用其中一部分字段 | 插件无法扩展字段 |
| `ui/config_form.rs` | 按 kind 手工拼 `Row` | 插件表单无处安放 |
| `ui/tools_panel.rs` `ToolPage` | 封闭枚举 + 10 个写死的 match 分支 | 插件页无处安放 |
| `ui/dialogs.rs` 插件管理 | 硬编码 reverse / codec_tool 两行，只能启停 | 没有注册表 |
| 协议能力 | 只有内建的自动回复特例；没有"绑定到会话的协议引擎" | Modbus/水表模拟无处挂载 |

Python 原版的插件是"独立窗口 + 复用当前会话"，`create_widget(ctx)` 拿到主窗口后自己
读写通信。Rust 版要把这个模型内建化、类型化。

## 3. 总体方案

三层形态，第一期只做 L1，但 API 给后两层留位置：

| 层 | 形态 | 能力 | 什么时候做 |
|---|---|---|---|
| **L1 内置插件** | Rust crate，静态链接 | 全部：会话类型、协议、工具页、面板 UI | 第一期 |
| **L2 声明式设备** | TOML/JSON 设备描述 | 无 UI 的设备/从站模拟（寄存器表、帧模板、周期上报），宿主渲染通用界面 | 第二期（水表这类） |
| **L3 进程外插件** | 独立进程 + JSON-RPC | 无 UI 的协议算法，可用任意语言 | 可选 |

**为什么不做 dylib**：egui 的界面类型要跨动态库边界，Rust 没有稳定 ABI，egui 一升级就会
崩；插件带界面就必须编译期链接。第三方想不重编译，只能走 L2/L3。

```
┌──────────────────────────── 宿主 serial_net_tool ────────────────────────────┐
│ UI      ├ 新建会话（类型/模板来自注册表）  ├ 配置弹框（FieldSpec 渲染）        │
│         ├ 工具面板（内置页 + 插件页）      ├ 会话头部「插件」按钮 → 协议面板   │
│ Runtime ├ SessionState ─ Channel ─ worker thread                              │
│         └ PluginHost：协议实例分发 RX/TX/Tick，panic 隔离                     │
│ Registry└ channels / protocols / tools / templates（启动时注册）              │
└──────────────────────────────────────────────────────────────────────────────┘
      ▲ 静态链接                  ▲ 进程外（可选）           ▲ 声明式（可选）
 snp-api trait 实现           JSON-RPC sidecar             TOML 设备描述
```

## 4. 核心抽象

### 4.1 插件与注册表

```rust
pub struct PluginMeta {
    pub id: &'static str,
    pub name: Localized,        // { zh: "Modbus 主从站", en: "Modbus Master/Slave" }
    pub version: &'static str,
    pub author: &'static str,
    pub description: Localized,
}

/// 双语字符串；插件不依赖宿主 i18n 表，自己的文案自己带。
pub struct Localized { pub zh: &'static str, pub en: &'static str }

pub trait Plugin: Send + Sync {
    fn meta(&self) -> &'static PluginMeta;
    fn register(&self, reg: &mut Registry) {}   // 默认什么都不注册
}

pub struct Registry {
    pub channels: Vec<Box<dyn ChannelProvider>>,
    pub protocols: Vec<Box<dyn Protocol>>,
    pub tools: Vec<Box<dyn ToolProvider>>,
    pub templates: Vec<SessionTemplate>,
}
```

注册在 `plugins/registry.rs` 汇总（`register_plugins!` 宏），feature 控制编译进哪些插件：

```rust
pub fn registry() -> Registry {
    let mut reg = Registry::default();
    reg.add(modbus::PLUGIN);
    #[cfg(feature = "plugin-meter-sim")]
    reg.add(meter_sim::PLUGIN);
    reg
}
```

插件 id 全局唯一，注册时就校验；`config["disabled_plugins"]` 已有的启停机制直接复用。

### 4.2 会话类型扩展

```rust
pub struct ChannelDef {
    pub code: &'static str,             // "websocket"
    pub name: Localized,
    pub icon_svg: &'static [u8],        // 插件自带图标
    pub supports_peers: bool,           // 多客户端定向发送（类 TCP 服务端）
    pub supports_subscriptions: bool,   // 运行期订阅（类 MQTT）
}

pub trait ChannelProvider: Send + Sync {
    fn def(&self) -> ChannelDef;
    fn groups(&self) -> &'static [FieldGroup];       // 表单结构
    fn defaults(&self) -> Map<String, Value>;
    fn validate(&self, cfg: &Map<String, Value>) -> Result<(), Localized>;
    fn summary(&self, cfg: &Map<String, Value>, lang: Lang) -> String;
    fn open(&self, cfg: &Map<String, Value>, bus: ChannelBus)
        -> Result<ChannelHandle, Localized>;
}

pub struct ChannelBus {                 // 宿主给的收发管道
    pub commands: Receiver<ChannelCommand>,
    pub events: Sender<ChannelEvent>,
}
```

**配置表单声明式**，插件不在配置框里画 egui，宿主统一渲染：

```rust
pub struct FieldGroup { pub title: Localized, pub fields: &'static [FieldSpec] }

pub struct FieldSpec {
    pub key: &'static str,          // cfg 里的键
    pub label: Localized,
    pub kind: FieldKind,
    pub default: Value,
    pub hint: Option<Localized>,
}

pub enum FieldKind {
    Text { width: f32 },
    Secret,
    Int { min: i64, max: i64, suffix: &'static str },
    Bool,
    Choice(&'static [Choice]),
    SerialPort,                     // 复用宿主的端口枚举
    Host,                           // 主机名/IP 校验
    Path { save: bool },
}
```

好处：和内置类型的配置框长得一样、自动支持中英双语、自动适配 1–5 列响应式布局，
`validate`/`summary`/`defaults` 和"保存并连接"共用同一套逻辑；L2 的 TOML 也能复用。

配置本身仍存在 `Session.cfg`（就是现有 JSON map，插件自己解释），**不为每个会话类型给
`Session` 加字段**；只有协议绑定另存会话顶层 `plugins`（见 4.3），保证老配置和 Python 版互通。

**`ChannelKind` 改造**：改成 `&'static str` 的 newtype：

```rust
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChannelKind(&'static str);

impl ChannelKind {
    pub const SERIAL: Self    = Self("serial");
    pub const TCP_CLIENT: Self = Self("tcp_client");
    // ...
    pub fn code(self) -> &'static str { self.0 }
    pub fn all() -> impl Iterator<Item = ChannelKind>;  // 内置 + 注册表
}
```

- `&'static str` 是 `Copy`，newtype 仍是 `Copy`，77 处引用大多是机械替换成 `ChannelKind::SERIAL`；
- `match kind { ... }` 改成 `match kind.code() { "serial" => ..., _ => ... }`；
- 序列化仍是 `"serial"` 字符串，老配置直接可用，不需要迁移脚本。

### 4.3 协议扩展（重点）

```rust
pub struct ProtocolDef {
    pub id: &'static str,
    pub name: Localized,
    pub kinds: &'static [&'static str],   // 允许挂载的会话类型；["*"] 表示任意
    pub icon_svg: &'static [u8],
}

pub trait Protocol: Send + Sync {
    fn def(&self) -> ProtocolDef;
    fn create(&self, cfg: &Map<String, Value>) -> Box<dyn ProtocolInstance>;
}

pub trait ProtocolInstance: Send {
    fn on_attach(&mut self, ctx: &mut SessionCtx) {}
    fn on_rx(&mut self, frame: &RxFrame, ctx: &mut SessionCtx);
    fn on_tx(&mut self, data: &[u8], ctx: &mut SessionCtx) {}
    fn on_tick(&mut self, ctx: &mut SessionCtx) {}
    fn wants_tick(&self) -> Option<Duration> { None }   // None = 不需要定时
    fn ui(&mut self, ui: &mut egui::Ui, ctx: &mut SessionCtx) {}
    fn save(&self) -> Value { Value::Null }             // 写回 session.plugins[i].config
}

/// 一帧接收数据（粘包重组之后），附带来源信息。
pub struct RxFrame<'a> {
    pub data: &'a [u8],
    pub peer: Option<&'a str>,      // TCP 服务端的多客户端
    pub topic: Option<&'a str>,     // MQTT
}
```

`SessionCtx` 是插件与宿主之间唯一的桥：

```rust
impl SessionCtx<'_> {
    pub fn send(&self, data: &[u8]) -> Result<(), String>;      // 走会话当前定向目标
    pub fn send_to(&self, peer: &str, data: &[u8]);             // TCP 服务端多客户端
    pub fn status(&self) -> ChannelStatus;
    pub fn now(&self) -> Instant;
    pub fn log(&mut self, level: LogLevel, msg: impl Into<String>);
    pub fn repaint(&self);
    pub fn lang(&self) -> Lang;
}
```

设计要点：

- **RX 分发点**：`SessionState::handle_rx` 里，解码并写入日志之后、自动回复之前。
  插件拿到的是和日志一致的帧；插件不消费帧，日志照常显示。
- **TX 一致**：插件发数据走 `SessionCtx::send`，和手动发送同一条路径，日志标记 TX、
  统计计入 TX 字节数，自动回复也能看到。
- **定时**：UI 线程按 `wants_tick` 节流调用 `on_tick`（宿主已有 40ms/250ms 重绘节拍）。
  禁止在回调里阻塞；重活由插件自己 spawn 线程，`SessionCtx` 可克隆到线程里发送。
- **绑定粒度是会话级**，持久化在会话顶层的 `plugins` 数组（**不放 `cfg` 里**）：

  ```json
  {
    "id": "ea455bfa", "kind": "serial", "name": "串口",
    "cfg": { "port": "COM4", "baud": "115200" },
    "plugins": [
      { "id": "modbus", "enabled": true,
        "config": { "role": "slave", "unit_id": 1, "registers": [] } }
    ]
  }
  ```

  为什么放顶层：Python 版打开会话时会用表单值**重建** `cfg`（`session_config.get_config()`
  只返回已知字段），`cfg` 里的插件键会被丢掉；而顶层键 Python 是整份字典保存的，能原样保留。

  对应地给 `Session` 加一个向后兼容的字段：

  ```rust
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub plugins: Vec<PluginBinding>,   // 旧配置没有这个键 → 空 Vec；为空时不写出
  ```

  打开会话时实例化并 attach，关闭时 drop 并 `save()`；配置框不出现插件字段（插件面板里改）。

- **界面**：会话头部出现「插件」按钮（plug 图标），点开该会话已绑定协议的面板
  （非模态 `egui::Window`，和 Python 原版的独立窗口体验一致）；未绑定时变成"绑定插件"，
  列出该 kind 支持的协议。

**绑定交互**（和 Python 原版"插件窗口复用当前会话"对齐，但更明确）：

1. 会话头部「插件」按钮 → 面板列出该会话已绑定的协议（带状态点）+「添加协议」；
2. 选协议 → 生成一条 binding（默认配置）→ 直接打开它的面板；
3. 面板内可编辑参数、启用/停用、移除绑定；绑定变化立即写回 `session.plugins` 并保存配置；
4. 会话未打开时，面板仍可编辑并保存配置，只是引擎不运行（面板顶部提示"未连接"）；
5. 同一会话可绑多个协议（例如 Modbus 从站 + 主动上报），互不干扰；
   同一协议在一条会话上默认只允许一个实例（主站/从站通过 `role` 区分即可）。

### 4.4 工具页扩展

```rust
pub trait ToolProvider: Send + Sync {
    fn def(&self) -> ToolDef;               // id / name / icon / 是否需要会话
    fn create(&self) -> Box<dyn ToolInstance>;
}

pub trait ToolInstance {
    fn ui(&mut self, ui: &mut egui::Ui, ctx: &mut ToolCtx);
}
```

`ToolPage` 枚举保留内置页；工具面板页面列表 = 内置 + 注册表，插件页同样受
`disabled_plugins` 控制（现有 reverse / codec_tool 就是这么做的，先迁到注册表即可）。

### 4.5 会话模板（低成本覆盖"协议型会话"）

很多"新会话类型"其实是「串口 + 某协议」：

```rust
pub struct SessionTemplate {
    pub id: &'static str,
    pub name: Localized,
    pub kind: ChannelKind,
    pub cfg: fn() -> Map<String, Value>,       // 预填参数
    pub protocols: &'static [&'static str],    // 自动绑定（可选）
}
```

新建会话对话框除了类型，还列出模板（"串口 + Modbus RTU 从站"、"TCP + 水表模拟"）。
这样水表模拟设备不必新增一种 ChannelKind，只在 P1 用模板机制省事。

## 5. 线程模型与性能

- 协议实例跑在 **UI 线程**（`on_rx/on_tx/on_tick/ui` 都在 UI 线程），API 明确禁止阻塞；
- 宿主每帧给插件分发留时间预算（建议 2ms），超时只记一次警告；
- `RxFrame` 是借用引用，零拷贝；插件要留存自己复制；
- 高速模拟（每秒上千帧）走插件线程 + `SessionCtx::send`（crossbeam Sender 线程安全）。

## 6. 宿主接入点（改哪里）

| 文件 | 改动 |
|---|---|
| `src/model.rs` | `ChannelKind` → newtype；`all()` 查注册表 |
| `src/channel/mod.rs` | `open()` 先查注册表，再走内置 match |
| `src/ui/dialogs.rs` | 新建会话类型列表、插件管理列表来自注册表 |
| `src/ui/config_form.rs` | 增加 FieldSpec 渲染分支；内置类型表单可先保留 |
| `src/ui/config_dialog.rs` | 校验/摘要委托给 provider |
| `src/ui/icons.rs` | kind 图标改由 `ChannelDef.icon_svg` 提供 |
| `src/ui/state.rs` | open 后 attach 协议；RX/TX/tick 分发；关闭时保存 |
| `src/ui/mod.rs` | 会话头部插件按钮、协议面板、工具页动态列表 |
| `src/ui/tools_panel.rs` | 页面列表 = 内置 + 插件 |

## 7. 数据与持久化

| 数据 | 位置 | 说明 |
|---|---|---|
| 会话级插件绑定 | `session.plugins[]`（会话顶层数组） | `{ id, enabled, config }`；Python 版整份保存会保留，放 `cfg` 里会被丢 |
| 应用级插件配置 | `config["plugins"][id]` | 例如"上次选中的设备型号" |
| 启用/禁用 | `config["disabled_plugins"]` | 已存在，直接复用 |
| 插件大文件 | `~/.serial_net_tool/plugins/<id>/` | 寄存器表、设备档案，由插件用 `config_dir()` 拼路径 |

会话保存/导入导出沿用现有逻辑；`plugins` 为空时不写进 JSON，老配置读入后就是空数组。

## 8. 错误隔离与安全

- 宿主对所有插件回调 `catch_unwind`：panic → 该会话内该插件被禁用、状态栏报错、
  插件管理里显示"异常"；不影响其他会话和宿主；
- 插件 id 唯一性校验，重复注册直接 panic（开发期暴露）；
- 禁用某插件时：通道类型从新建列表消失；协议不再 attach；工具页隐藏；
- L1 是自家代码，不做沙箱；L3 进程外天然隔离，可选沙箱。

## 9. 首批插件设计

### 9.1 Modbus 主站/从站（移植 Python `modbus_tool`）

- 类型：Protocol，id `modbus`，支持 `serial` / `tcp_client` / `tcp_server`
- 帧：RTU（CRC16）、ASCII、TCP MBAP；现有 `src/tools/modbus.rs` 的编解码抽到共享 crate
  `crates/snp-modbus`，宿主工具页和插件共用同一套实现，不重复写
- **从站**：寄存器表（线圈 / 离散输入 / 保持 / 输入寄存器，按名称+地址+数据类型
  uint16/int16/uint32_be/le/int32/float32），收到读/写请求自动应答，支持写后校验
- **主站**：轮询表（从站号、功能码、起始地址、数量、周期），响应解析进表格，超时/异常码高亮
- 界面：一个窗口两个页签（寄存器表 / 轮询表）+ 底部报文行
- 数据：`session.plugins[]` 中 id 为 `modbus` 的那一条
- 验收：单元测试喂帧断言应答字节（含异常码、CRC 错帧丢弃）；真机/虚拟串口回环

### 9.2 水表模拟设备

- 类型：Protocol + 模板（"串口 + 水表模拟"），id `meter_sim`
- 设备档案：型号、表号、地址（设备号）、口径、单位、协议（CJ/T 188 或自定义帧）
- 值模型：瞬时流量、累计流量、压力、阀门、电池、报警位；支持手动改值、按曲线变化、故障注入
- 行为：应答读表请求；可选周期主动上报；同一会话可绑多个表号（多点）
- 界面：值表格 + 事件注入（掉电/报警/阀门动作）
- 后续：把"值 + 帧模板"抽成 L2 的 TOML 描述，新表型零代码

### 9.3 新会话类型示例（验证 ChannelProvider）

- 建议先用**回环测试通道**（feature 开关）验证 API 全链路，成本最低；
- 再做 WebSocket 或命名管道，作为"新会话类型"的正式样例。

## 10. 目录结构

```
Cargo.toml                  # [workspace] members = ["crates/*", "plugins/*"]
crates/snp-api/             # 插件 API：trait / FieldSpec / Localized / SessionCtx / 测试夹具
crates/snp-modbus/          # Modbus 帧编解码（宿主工具页 + 插件共用）
plugins/modbus/             # Modbus 主/从站
plugins/meter-sim/          # 水表模拟
plugins/example-loopback/   # 新会话类型样例（feature 打开）
src/                        # 宿主（现有代码）
```

`snp-api` 里 `pub use egui; pub use crossbeam_channel; pub use serde_json;`，
并把共享类型（`Lang`、`LogLevel`、`ChannelKind`、`ChannelStatus`）也放进 api，
宿主 `pub use snp_api::...` 而不是各留一份，保证插件和宿主是同一批类型。
插件 crate 只依赖 `snp-api`（和按需的 codec crate），避免 egui 版本漂移导致 UI 崩溃。

## 11. 实施阶段

| 阶段 | 内容 | 产出 | 预估 |
|---|---|---|---|
| **P0** | api crate + Registry + 插件管理列表（迁 reverse/codec） | 行为不变，插件有注册表 | 1–2 天 |
| **P1** | `ChannelKind` newtype + FieldSpec 表单 + 会话模板 + 回环通道样例 | 能新增会话类型 | 2–3 天 |
| **P2** | `ProtocolInstance` + 绑定/面板/tick + 移植 Modbus 主从站 | 首个真实协议插件 | 3–5 天 |
| **P3** | 水表模拟（值模型 + 模板 + 事件注入） | IoT 模拟设备可用 | 2–4 天 |
| **P4** | L2 声明式设备（TOML）+ 插件开发文档/模板 | 新设备零代码 | 3–5 天 |
| 可选 | L3 进程外插件 | 第三方语言接入 | 视需求 |

P0、P1 不改现有界面行为；P2 起逐步接入会话头部与工具面板。

## 12. 测试策略

- 注册表：id 唯一、启停状态、kind 序列化往返（老配置 `"serial"` 仍能读）
- FieldSpec：默认值 → cfg、校验失败提示、摘要文案（中英）
- 协议分发：喂 RX 帧断言 TX 字节（Modbus 读/写、异常码、CRC 错帧丢弃、半帧缓存）
- 主站轮询：超时、重试、异常码、轮询表增删
- 生命周期：打开/关闭 attach/detach、配置保存与恢复、panic 隔离
- UI 冒烟：沿用 `tools/capture.ps1` + `click_client.ps1` 截插件窗口

## 13. 待确认

1. **插件形态**：确认只做编译期内置插件、不做 dylib 动态加载？（建议：是）
2. **仓库结构**：接受 `crates/` + `plugins/` 的 workspace 改造吗？还是先把插件放在
   `src/plugins/` 里、仍单 crate？
3. **首批实现**：先做 Modbus 主从站（P2），还是先做水表模拟（P3）？
4. **绑定粒度**：协议按会话绑定（建议、和 Python 原版一致），还是全局单实例？
