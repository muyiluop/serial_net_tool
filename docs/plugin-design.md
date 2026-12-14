# 插件机制设计方案 v3（WebAssembly 运行时）

> 状态：**协议类 + 工具类均已实现**（wasmtime + 在线/本地安装 + Modbus 从站 / 校验 / Hex 示例）
>
> 实现：`src/plugin/`（runtime/install/ui_bridge）、`crates/snp-plugin-abi`、`crates/snp-plugin-sdk`、
> `plugins/{modbus_sim,checks,hexlab}`；界面入口：工具菜单「插件管理」、会话头部「插件」、右侧工具下拉。
> 客户端渲染仍是**声明式 JSON UI**，插件不直接调用 egui。

## 0. v2 变更速览

| 变更 | v1（旧） | v2（现在） |
|---|---|---|
| 分类 | 只有协议 | `protocols` → 协议类；`tools` → 工具类；一个插件可同时提供 |
| 协议面板 | 全局 `egui::Window` 浮窗 | **会话工作区的标签页**：与「通信日志」并排，选中即占满整块区域 |
| 工具入口 | 写死的内置枚举 | 内置工具与插件工具**平铺在同一个下拉**里 |
| 插件示例 | modbus_sim（32 寄存器） | modbus_sim 0.3（动态点表/值生成器/事件规则）、checks、hexlab |

## 1. 为什么 WASM 比原生 dll 更适合这里

| 维度 | 原生 dll（v2） | **WASM（本方案）** |
|---|---|---|
| 分发 | 每个平台/架构各一份，还要处理依赖 dll | **一个 `.wasm` 全平台通用**，通常几百 KB |
| 安装/更新 | 运行中的 dll 不能覆盖，必须重启 | 可以**卸载旧实例、加载新实例**，安装后立即生效 |
| 崩溃影响 | 段错误直接带走宿主 | 沙箱内异常只让该实例失败，宿主照常运行 |
| 死循环/内存 | 只能靠插件自觉 | **燃料（fuel）+ 内存上限**，超了强制中断 |
| ABI 稳定性 | C 结构体布局，宿主升级要重编插件 | WASM 二进制格式稳定，接口用**函数序号/签名 + 版本号** |
| 安全 | 本机权限，能读文件、开端口 | 默认零权限，能做什么全靠宿主显式提供 |
| 开发门槛 | Rust 工具链 + 同平台编译 | Rust 工具链 + `wasm32-wasip1` target，一条 cargo 命令 |
| 性能 | 原生 | wasmtime JIT 接近原生；协议解析/设备模拟完全够 |
| 体积 | 0 | wasmtime 约 +10MB（可换 wasmi 约 +1MB） |

这也正是 Zed（扩展系统）、Lapce、Extism 生态的选择：**插件不是"动态链接库"，
而是"可沙箱执行的模块"**，宿主只暴露受控能力。

### 1.1 代价（必须接受）

1. **插件不能直接开 socket / 串口 / 读写任意文件**，只能调用宿主提供的原语
   （`tcp_connect`、`serial_open`、`udp_bind`…）。这反而让"新会话类型"有了清晰边界：
   插件定义**协议与行为**，宿主负责**传输**。
2. 不能用依赖系统 API 的 crate（tokio 网络、serialport 等）；纯计算 crate
   （serde、byteorder、crc、nom…）都能用。
3. 调试不如原生：靠日志 + wasmtime 的 backtrace，没有断点单步。

结论：**Modbus 主从站、水表模拟、协议解析、工具页 —— 全部适合 WASM**；
如果将来真要支持 CAN/BLE 这种宿主没有的传输，再单独给宿主加传输原语（而不是回退到 dll）。

### 1.2 当前实现

已落地：

- **运行时**：wasmtime，每次调用 5000 万 fuel、64MB 内存上限；最小 WASI（random/clock/fd_write），
  插件读不到文件、开不了 socket；
- **加载**：`%USERPROFILE%\.serial_net_tool\plugins\<id>\{manifest.json,plugin.wasm}`，
  校验 `api` 与 sha256，加载失败在插件管理里显示原因，不影响其他插件；
- **安装**：插件管理里「安装本地插件包…」选 zip；或「在线插件」拉 `index.json`（GitHub 静态文件）
  下载、校验、安装；安装/卸载后**立即重新加载**，不需要重启；
- **协议类**：会话头部「插件」菜单绑定/解绑；绑定存 `session.plugins`，打开会话时 attach、
  关闭时保存插件导出的配置；面板**嵌在会话里**，多协议用 tab 切换；
- **工具类**：`snp_tool_ui/event`，工具与内置工具并列在下拉里；可注册多个工具，
  可以 `snp.fill_send` 把结果填进当前会话发送区；
- **数据面**：会话 RX 转发 `snp_protocol_rx`；插件 `snp.send` 走宿主正常发送路径
  （日志标 TX、统计计入）；50ms tick；
- **界面**：声明式 JSON 节点 `vstack/hstack/flow/card/modal/label/dim/status/separator/button/
  checkbox/number/text_edit/text_area/combo/tabs/table`，`flow` 按宽度自动换行排列卡片，
  `modal` 是带遮罩的居中弹框（编辑表单用它），表格支持可编辑数字、勾选单元格与滚动；
- **示例插件**：`plugins/modbus_sim`（Modbus 从站 0.3：点表 + 生成器 + 规则）、`plugins/checks`（CRC/校验和）、
  `plugins/hexlab`（字节反转/编解码）。

暂未实现（设计里已留位置）：

- 第三方传输原语（插件自建连接）；
- 签名校验、崩溃兜底标记；
- 协议 RX/TX 的可选拦截（当前 RX 只旁听、TX 不经过插件）。

## 2. 架构

```
                     ┌──────────────── 宿主 serial_net_tool.exe ────────────────┐
 在线目录 index.json │ 插件管理：安装 / 更新 / 卸载 / 启停                        │
        │            │   │                                                      │
        ▼            │   ├─ PluginStore：plugins/<id>/manifest.json + plugin.wasm │
   download .zip ───▶│   │                                                      │
                     │   ├─ WasmRuntime（wasmtime）                              │
                     │   │    ├ Engine/Module（编译缓存）                        │
                     │   │    ├ Store：fuel、内存上限、epoch 中断                │
                     │   │    └ 导入函数：log/send/repaint/timer/kv/now         │
                     │   │                                                      │
                     │   └─ PluginHost：把会话 RX/TX/Tick 转发给实例              │
                     │        界面：插件返回 JSON 树 → 宿主 egui 渲染 → 事件回传  │
                     └──────────────────────────────────────────────────────────┘
        ▲ wasm 导入/导出（函数序号 + 版本号）        ▲ 宿主传输层（串口/TCP/UDP/TLS）
   插件是独立编译的 .wasm，不含平台相关代码      插件只描述协议，I/O 由宿主代理
```

## 3. 插件包与 manifest

```
water_meter-1.0.0.zip
├── manifest.json
├── icon.svg
├── plugin.wasm               # 全平台同一份
└── README.md                 # 可选

%USERPROFILE%\.serial_net_tool\plugins\<id>\
├── manifest.json
├── plugin.wasm
├── icon.svg
└── data\                     # 插件私有数据（宿主提供的 kv/文件原语只能访问这里）
```

```json
{
  "schema": 1,
  "id": "water_meter",
  "name": { "zh": "水表模拟设备", "en": "Water Meter Simulator" },
  "version": "1.0.0",
  "api": 1,
  "min_host": "0.2.0",
  "authors": ["attach"],
  "description": { "zh": "按 CJ/T 188 应答读表", "en": "CJ/T 188 meter simulator" },
  "wasm": "plugin.wasm",
  "sha256": "…",
  "permissions": ["session.read", "session.write", "storage"]
}
```

- `api`：插件接口版本，宿主只加载匹配的版本（见 §5.4）；
- `permissions`：声明需要的能力，安装时展示给用户；宿主只授予声明过的。
  第一版可只做 `session.read` / `session.write` / `storage` 三种。

## 4. 运行时（wasmtime）

```rust
let mut config = wasmtime::Config::new();
config.consume_fuel(true);          // 允许按调用设置燃料
config.epoch_interruption(true);    // 允许超时中断
config.cranelift_opt_level(OptLevel::Speed);
let engine = Engine::new(&config)?;

let module = Module::from_file(&engine, wasm_path)?;   // 可缓存编译结果

let mut store = Store::new(&engine, HostState::new(...));
store.limiter(|s| &mut s.limits);                       // 内存上限，例如 64MB
store.set_fuel(20_000_000)?;                            // 每次调用重设

let mut linker = Linker::new(&engine);
linker.func_wrap("snp", "log", |mut caller: Caller<'_, HostState>, level: i32, ptr: u32, len: u32| {
    let msg = read_utf8(&caller, ptr, len);             // 从插件线性内存读
    caller.data_mut().log(level, msg);
})?;
// …send / repaint / set_timer / kv_get / kv_set / now_ms

let instance = linker.instantiate(&mut store, &module)?;
```

要点：

- **每次调用都重设 fuel**（例如 2000 万条指令 ≈ 几十毫秒），超了返回 trap，
  宿主记一次"调用超时"并跳过本帧，不影响其他插件；
- 内存上限用 `StoreLimits`（如 64MB），超了实例 trap；
- 编译结果可缓存（`Module::serialize`），避免每次启动重新 JIT；
- **实例可以整体丢弃**：卸载、禁用、升级 = drop store + module，
  不需要重启进程（这一点是 dll 做不到的）。

### 4.1 为什么不用 Extism

[Extism](https://extism.org) 是现成的 wasm 插件框架（自带 PDK 和 host functions），
能省一些胶水代码，但会绑定它的调用模型（每次调用一个 bytes 请求/响应）和运行时版本。
我们的接口（会话回调、UI 树、定时）与它的模型不完全贴合，直接基于 wasmtime 写
大约 600 行胶水，控制力更强。可以作为原型阶段的备选。

### 4.2 wasmtime 还是 wasmi

| | wasmtime（推荐） | wasmi |
|---|---|---|
| 执行 | Cranelift JIT，接近原生 | 解释执行，慢 5–10 倍 |
| 体积 | exe 增加约 10MB | 约 1MB |
| 诊断 | backtrace、trap 信息完整 | 较弱 |
| WASI | `wasmtime-wasi` 完整 | 有 `wasmi_wasi`，功能较少 |

协议模拟、Modbus 轮询这类负载用 wasmi 也够；先上 wasmtime，若要控制体积再评估切换。

## 5. 插件接口（WASM 导入/导出）

WASM 没有跨模块函数指针，全部用**固定导出名 + 索引**。

### 5.1 插件导出

```text
snp_abi() -> i32                       // 返回接口版本
snp_init(cfg_ptr, cfg_len) -> i32      // 宿主传入插件级配置
snp_register() -> i64                  // 返回 (ptr<<32 | len)，JSON 扩展描述
snp_alloc(len) -> ptr                  // 宿主写入插件内存用
snp_free(ptr, len)

// 通道（新会话类型），idx 来自 snp_register 的顺序
snp_channel_open(idx, cfg_ptr, cfg_len) -> i32
snp_channel_send(idx, session_id, data_ptr, len)
snp_channel_close(idx, session_id)
snp_channel_ui(idx, cfg_ptr, cfg_len) -> i64      // 配置表单 JSON

// 协议
snp_protocol_attach(idx, session_id, cfg_ptr, cfg_len) -> i32
snp_protocol_detach(idx, session_id)
snp_protocol_rx(idx, session_id, data_ptr, len, peer_ptr, peer_len)
snp_protocol_tx(idx, session_id, data_ptr, len)
snp_protocol_tick(idx, session_id, now_ms)
snp_protocol_ui(idx, session_id) -> i64            // 面板 JSON
snp_protocol_event(idx, session_id, json_ptr, len)
snp_protocol_save(idx, session_id) -> i64          // 返回要持久化的 JSON

// 工具页
snp_tool_ui(idx, req_ptr, req_len) -> i64
snp_tool_event(idx, json_ptr, len)
```

`snp_register` 返回的 JSON（宿主据此生成会话类型、插件面板入口、工具页）：

```json
{
  "channels":  [{ "id":"ws", "name":{"zh":"WebSocket","en":"WebSocket"}, "icon":"..." }],
  "protocols": [{ "id":"modbus", "name":{"zh":"Modbus 主从站","en":"Modbus"},
                  "kinds":["serial","tcp_client","tcp_server"] }],
  "tools":     [{ "id":"modbus_tool", "name":{"zh":"Modbus 报文","en":"Modbus Frame"} }]
}
```

### 5.2 宿主导入

```text
snp.log(level, ptr, len)                       // 日志进会话日志/插件日志
snp.send(session_id, ptr, len)                 // 注入 TX（走正常发送路径）
snp.repaint()                                  // 请求重绘
snp.set_timer(session_id, interval_ms)         // 让宿主按间隔调 snp_protocol_tick
snp.now_ms() -> i64
snp.save_config(session_id, ptr, len)          // 持久化到 session.plugins[i].config
snp.kv_get(key_ptr, key_len, out_ptr, out_cap) -> i32   // 插件私有存储
snp.kv_set(key_ptr, key_len, val_ptr, val_len) -> i32
snp.transport(...)                             // 见 §6：宿主代理 I/O（第二期）
```

内存约定：

- **宿主写入插件内存**：调 `snp_alloc` 拿到 ptr，写入，调用导出函数，再 `snp_free`；
- **插件返回数据**：写入自己的内存，返回 `(ptr<<32)|len`，宿主立即拷贝，然后调
  `snp_free` 释放；
- 所有字符串 UTF-8；禁止在插件里保存宿主给的指针（只在下一次调用前有效）。

### 5.3 生命周期

```
启动 → 加载 manifest → 校验 sha256/api → 编译 module（可缓存）
     → 每个插件一个 Store/Instance → snp_init → snp_register
打开会话 → 已绑定的协议 snp_protocol_attach
收数据   → snp_protocol_rx（宿主 UI 线程，带 fuel 上限）
每帧     → snp_protocol_tick（按插件声明的间隔）
面板可见 → snp_protocol_ui → JSON → 宿主渲染
用户操作 → 宿主发 snp_protocol_event
关闭会话 → snp_protocol_save → detach
禁用/卸载/升级 → drop 实例（可立即完成，无需重启）
```

插件在宿主 UI 线程同步执行，**没有线程**：耗时逻辑要拆到多次 tick，
或者交给宿主提供的异步原语（文件、网络传输）。单次调用有 fuel 上限，超时会被中断。

### 5.4 版本

- `snp_abi()` 必须等于宿主常量，否则拒绝加载并提示"插件需要更新"；
- manifest 的 `api` 与之一致，双保险；
- 接口只做加法：新增导出函数用新的 `snp_*_v2` 名字，宿主按版本探测；
- 老插件在新宿主上继续可用（这是 WASM 相对 dll 的最大优势）。

### 5.5 会话绑定与持久化

- 协议绑定存**会话顶层** `plugins: [{ id, enabled, config }]`，不放 `cfg` 里：
  Python 版打开会话时会用表单值重建 `cfg`（只保留认识的字段），插件键会被丢掉；
  顶层键 Python 是整份保存的，能原样保留。
- 打开会话时 `attach`，关闭时 `save + detach`；面板里改配置即时写回并保存配置文件。
- `snp_save_config` 由宿主落到对应 binding 的 `config` 字段。

### 5.6 宿主侧改造（改哪里）

| 文件 | 改动 |
|---|---|
| 新增 `src/plugin/` | `runtime.rs`（wasmtime 引擎/实例池）、`loader.rs`（manifest/校验）、`host.rs`（导入函数）、`ui_bridge.rs`（JSON UI 渲染 + 事件）、`manager.rs`（安装/更新/卸载） |
| `Cargo.toml` | 加 `wasmtime`、`wasmtime-wasi`、`zip`、`ureq`、`sha2` |
| `src/model.rs` | `ChannelKind` 由枚举改为字符串 newtype（保持 `Copy`，77 处引用机械替换；序列化仍是 `"serial"`） |
| `src/ui/dialogs.rs` | 新建会话类型列表、插件管理（在线/已装/更新/卸载）来自注册表 |
| `src/ui/config_form.rs` | 增加"插件配置表单"分支（渲染插件返回的 JSON 树） |
| `src/ui/state.rs` | attach/detach、RX/TX/tick 转发、保存插件配置 |
| `src/ui/mod.rs` | 会话头部插件按钮、协议面板窗口 |
| `src/ui/tools_panel.rs` | 页面列表加插件页 |

## 6. 能力：插件怎么"提供新会话类型"

WASM 不能直接开 socket，所以把"传输"和"协议"拆开：

- **宿主传输层**（已有能力）：串口、TCP 客户端/服务端、UDP、TLS。
  以后按需加：WebSocket、命名管道、HTTP。
- **插件**：拿到会话的字节流事件，决定如何组帧、何时应答、状态机怎么走。
  一个"新会话类型" = 宿主传输 + 插件协议 + 插件配置表单。

第二期给插件加**受限传输原语**，让它能自己建连接：

```text
snp_net_connect(host_ptr, host_len, port, tls) -> conn_id
snp_net_send(conn_id, ptr, len)
snp_net_close(conn_id)
snp_serial_open(port_ptr, len, baud, data_bits, parity, stop_bits) -> conn_id
snp_conn_event(...)   // 宿主回调插件：连上/断开/收到数据
```

这样 WebSocket、私有 TCP 协议这类"新会话类型"插件就能自己实现；
CAN/BLE 这种宿主没有的传输，仍然需要宿主先加支持（和 dll 插件也一样）。

## 7. 界面协议（与 v2 相同）

插件不碰 egui，返回 JSON 树，宿主渲染：

```json
{"type":"vstack","children":[
  {"type":"hstack","children":[
    {"type":"label","text":"从站地址"},
    {"type":"number","id":"unit_id","value":1,"min":1,"max":247}
  ]},
  {"type":"table","id":"regs","columns":["名称","地址","类型","值"],
   "rows":[[{"text":"瞬时流量"},{"number":0},{"text":"uint16"},{"text":"12.5","editable":true}]],
   "can_add":true,"can_remove":true},
  {"type":"button","id":"apply","text":"应用","style":"primary"}
]}
```

事件：

```json
{"id":"unit_id","kind":"number","value":2}
{"id":"regs","kind":"table_edit","row":3,"col":3,"value":"13"}
{"id":"apply","kind":"click"}
```

第一版节点：`vstack` `hstack` `label` `button` `checkbox` `text_edit` `number`
`combo` `separator` `table` `log` `status`。之后陆续加了 `tabs` `card` `flow` `modal`，
后续按需加 `chart` `progress` `image`。

`modal` 是带遮罩的居中弹框：

```json
{"type":"modal","id":"edit","title":"编辑点位","width":520,"close":"pe_cancel","children":[…节点…]}
```

宿主不管弹框的开合状态：点标题栏 × 或按 Esc（且没有展开的下拉）时，它把 `close`
里的 id 当成一次 click 回传，由插件关掉对应的编辑态；点遮罩不关闭，避免误触丢编辑。
弹框不占父容器的布局，渲染在整个窗口之上，所以插件可以把它放在 UI 树的任意位置。

性能：只在面板可见时请求；插件缓存树，状态变化才重建；100 行表格的 JSON
约 10KB，按 10Hz 更新完全无压力。

## 8. 插件开发体验

```bash
rustup target add wasm32-wasip1
cargo new --lib water_meter
```

```toml
[lib]
crate-type = ["cdylib"]
[dependencies]
snp-plugin-sdk = { git = "…" }
serde_json = "1"
```

```rust
use snp_plugin_sdk::prelude::*;

#[derive(Default)]
struct Meter { /* 值模型 */ }

impl Plugin for Meter {
    fn register(&mut self, host: &mut Host) {
        host.protocol(Protocol::new("meter_sim", "水表模拟", "Meter Simulator")
            .kinds(&["serial", "tcp_client"]))
            .on_attach(|st, session, cfg| { /* 解析 cfg */ })
            .on_rx(|st, session, frame, host| {
                if let Some(reply) = st.answer(frame) { host.send(session, &reply); }
            })
            .ui(|st, session, ui| { ui.table("values", &st.rows()).button("alarm", "注入报警") });
    }
}

export_plugin!(Meter);
```

```bash
cargo build --release --target wasm32-wasip1
# target/wasm32-wasip1/release/water_meter.wasm + manifest.json → zip → 上传索引
```

宿主提供 `snp-plugin-sdk`（含 JSON UI builder、Host 封装、帧解析工具、测试夹具），
插件工程不依赖宿主源码。

## 9. 安装与更新

- 目录索引 `index.json`（GitHub Releases / 内网静态文件 / 任意 HTTP）：
```json
{
  "schema": 1, "api": 1,
  "plugins": [{
    "id": "water_meter", "version": "1.0.0", "api": 1,
    "name": {"zh": "水表模拟设备", "en": "Water Meter Simulator"},
    "description": {"zh": "…", "en": "…"},
    "download": "https://…/water_meter-1.0.0.zip",
    "sha256": "…", "size": 182734, "updated": "2026-12-10"
  }]
}
```

- 安装：下载 → 校验 sha256 → 解压到 `plugins/<id>.tmp` → 原子改名；
- **安装后立即加载**（wasm 没有文件锁问题），不需要重启；更新同理，先实例化新版本，
  成功后替换旧实例；
- 卸载：drop 实例 → 删目录，同样不需要重启；
- 网络：取 `index.json`、下载 zip 都走宿主 [`src/net.rs`](../src/net.rs)，
  自动识别环境变量 / Windows 系统代理 / PAC，遵守 `NO_PROXY`、`ProxyOverride`，
  请求经 HTTP CONNECT 隧道发出；插件自己仍然没有网络权限；
- 可选签名：manifest 带 ed25519 签名，宿主内置公钥校验官方插件。

**仓库里的自动发布**：`.github/workflows/plugins.yml` 在 `rust` 分支改动 `plugins/**` 时，
编译各插件并打包 zip 上传到 Release（tag `plugins`），再生成并提交 `plugins/index.json`
（下载地址指向 Release 资产）。应用默认目录地址就是该分支上的 `plugins/index.json`，
发版只需改 `plugins/<id>/manifest.json` 的 `version`。

## 10. 安全

- 默认零权限：插件不能读文件、不能开网络，只能用宿主给的 `snp.*` 导入；
- `permissions` 声明 + 安装时展示；`storage` 只落到插件自己的 `data/` 目录；
- fuel + 内存上限 + 调用超时，防止死循环/内存炸弹；
- trap/panic 只让该插件实例失效，宿主继续运行，插件管理里显示"运行异常"；
  插件保留 wasm name section，backtrace 里能看到插件自己的函数名；
- 在线安装仍是"下载代码运行"，签名 + sha256 + 来源提示要有。

## 11. 首批插件

### 11.1 Modbus 主/从站

- 协议插件，支持串口 / TCP 客户端 / TCP 服务端；
- RTU / ASCII / MBAP；从站寄存器表（线圈、离散输入、保持、输入；uint16/int16/
  uint32/float32），主站轮询表 + 超时/异常码；
- UI：寄存器表 + 轮询表 + 状态行；
- 移植 Python `plugins/modbus_tool`（engine 419 / frame 322 / register_map 228 行）。

### 11.2 水表模拟设备

- 协议插件 + 模板（"串口 + 水表模拟"）；
- 设备档案（表号/地址/口径/单位/协议）+ 值模型（瞬时/累计流量、压力、阀门、电池、报警）；
- 应答读表、周期主动上报、故障注入；UI 值表格 + 事件按钮。

### 11.3 回环插件（第一个验证品）

- 一个最小的 wasm 插件：注册一个"回环通道"，打开后把收到的数据原样回声；
- 用来验证：加载 → 注册 → 新会话类型出现 → 打开 → 收发 → 日志/统计 → UI 面板 →
  卸载 → 热更新。

## 12. 实施阶段

| 阶段 | 内容 | 产出 | 预估 |
|---|---|---|---|
| **W0** | wasmtime 集成 + SDK 骨架 + manifest/loader + 回环插件 | 能加载并运行一个真 wasm 插件 | 3–5 天 |
| **W1** | 宿主导入（send/log/timer/kv）+ JSON UI 桥 + 配置表单 + 协议面板 | 插件有完整界面、能收发 | 4–6 天 |
| **W2** | 在线目录 + 安装/更新/卸载 + 权限提示 + 体积/超时策略 | 在线安装可用 | 2–3 天 |
| **W3** | Modbus 主/从站插件（移植 + UI） | 首个实用插件 | 4–6 天 |
| **W4** | 水表模拟插件 | IoT 模拟设备 | 3–5 天 |
| 可选 | 受限传输原语（插件自建连接） | 真正的新传输类型 | 3–4 天 |

W0–W2 约两周，和 v2 的原生 dll 方案工作量相当，但换来跨平台单包、可热更新、崩溃隔离。

> 落地情况：W0（运行时/加载/SDK）、W1（JSON UI 桥/配置表单/协议面板）、
> W2（本地 zip + 在线目录 + 插件管理）、W3（Modbus 从站插件）已完成；W4 水表模拟未开始。

## 13. 备选方案

- **原生 dll**：只有一种情况值得——插件必须用宿主没提供的系统能力（CAN、BLE、专用驱动）。
  代价是平台矩阵、ABI 兼容、崩溃风险。可以以后再加，和 wasm 插件共存（同一个注册表）。
- **脚本（Lua）**：比 wasm 更轻、更好写，但性能和工程能力弱，且不能自带依赖；
  如果只想给同事写"水表模拟"这种小插件，脚本最省事。

## 14. 待确认

1. 运行时用 **wasmtime**（成熟、快、+10MB）还是 **wasmi**（小、慢）？
2. 第一版只做"协议 + 工具"插件，还是把"插件自建连接"（传输原语）也一起做？
3. 在线目录地址：GitHub Releases 静态 `index.json`，还是内网/自有服务器？
4. 首批插件先做 Modbus 主从站，还是水表模拟？
