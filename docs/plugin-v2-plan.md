# 插件体系 v2：协议类嵌入会话、工具类进侧栏

> 实施状态（2026-12）：M1 嵌入面板、M2 工具类插件、M3 Modbus 从站 v2 **已完成**；
> M4（RX/TX 拦截）暂缓。工具下拉按实际使用调整为**不分组**，插件工具与内置工具并列；
> 内置的 CRC / 校验和 / 字节反转 / 编解码已迁到 `plugins/checks`、`plugins/hexlab` 两个示例插件。

> 落地时的两处调整（以代码为准）：协议面板最终没有做成"独立面板 + 折叠 + 拖拽高度"，
> 而是直接并入**会话工作区的标签页**——`[通信日志] [Modbus 从站] …`，选中谁谁占满整块区域，
> 两者不再互相挤占高度；日志工具条同时压成单行，低频项收进「…」菜单。

> 目标：插件分成**协议类**和**工具类**两种形态；协议面板不再弹全局窗口，而是嵌进会话面板；
> 会话收发数据可以经过协议处理；同时重写 Modbus 从站，让它真正能拿来联调。

## 1. 现状与问题

### 1.1 现在是怎么跑的

- 插件在 `PluginManager::reload` 里加载，`snp_register` 返回 `{protocols, tools}`；
- 会话通过 `Session.plugins` 里的 `Binding` 绑定协议，连接时 `plugin_attach_session` 挂载；
- 收发：RX 在 `SessionState::handle_rx` 里**额外推一份**到 `plugin_rx`，UI 每帧
  `plugin_pump` 转给插件（`snp_protocol_rx`）；TX 完全不进插件；
- 面板：`plugin_windows` 用 `egui::Window` 画全局浮窗，`PluginPanel{ session, plugin, protocol }`
  存在 `App` 上，与会话面板无关。

### 1.2 具体问题

| 问题 | 现象 | 位置 |
|---|---|---|
| 面板是全局浮窗 | 开两个会话就两个窗口，切会话不跟随，最小化主窗后浮窗还在 | `src/ui/plugin_ui.rs:254` |
| 插件"分类"只做了一半 | `Registration.tools` 有定义，宿主**从未读取**；工具下拉是写死的 `ToolPage` 枚举 | `src/plugin/runtime.rs:249`、`src/ui/tools_panel.rs:21` |
| TX 不经过协议 | `snp_protocol_tx` 导出了但宿主从没调用，插件只能被动看 RX | `src/plugin/runtime.rs`（无调用点） |
| RX 只能"旁听" | 插件无法拦截、改写、抑制帧，日志必然显示原始字节 | `src/ui/state.rs:395` |
| Modbus 从站难用 | 固定 32 个寄存器/线圈；表格只能拖拽或双击改值；没有地址/名称编辑；没有报文视图；表格高度被限制在 220px；不支持异常码、广播、多 unit、32 位/浮点视图 | `plugins/modbus_sim/src/lib.rs:202` |
| 配置可能丢 | 只在关闭会话或卸载时 `save`，程序崩溃/强杀就丢 | `plugin_detach_session` |
| 面板不随会话状态变化 | 未连接时仍展示完整面板，只加一行小字提示 | `plugin_windows` |

结论：不是"插件机制不行"，是**插件没有位置（工具区）、面板没有归属（会话）、数据没有通路（TX/拦截）**。

## 2. 分类模型

不改 manifest 结构，分类由插件自己注册的内容决定（一个插件可以同时是两类）：

```json
// snp_register() 返回
{
  "protocols": [
    { "id": "modbus", "name_zh": "Modbus 从站", "kinds": ["serial", "tcp_client", "tcp_server", "udp"] }
  ],
  "tools": [
    { "id": "modbus_map", "name_zh": "Modbus 寄存器表", "name_en": "Modbus Map" }
  ]
}
```

| 类别 | 判定 | 出现在哪 | 生命周期 |
|---|---|---|---|
| 协议类 | `protocols` 非空 | 会话头部「插件」菜单 → 绑定 → 会话面板里的 tab | 跟随会话连接/断开 |
| 工具类 | `tools` 非空 | 右侧「工具」下拉 → 插件工具分组 | 全局常驻，不绑定会话 |
| 混合 | 两者都有 | 两处都出现 | 各自独立实例 |

工具类插件可以拿到**当前会话的只读上下文**（类型、名称、是否连接），并能"填充发送区 / 立即发送 /
写状态栏"，复用现有 `ToolAction`。这样"Modbus 报文构造"将来可以做成工具类插件，直接往当前会话发。

插件管理窗口增加一列「类型」：`协议` / `工具` / `协议 + 工具`，并显示它注册了哪些 id。

## 3. 界面方案

### 3.1 协议面板：嵌进会话面板

![协议面板嵌入会话（草图）](plugin-v2-mock.png)

```
┌────────────────────────────────────────────── 会话头 ─────────────────────────────────────────────┐
│ 串口 [串口] — COM4·115200·8N1            未连接  插件▾  ⚙   打开                                  │
├───────────────────────────────────────────────────────────────────────────────────────────────────┤
│ ［Modbus 从站］［Modbus 主站］  ＋        ⟳   ⏷ 折叠                       高度可拖拽 ↕            │  ← 协议 tab 行
├───────────────────────────────────────────────────────────────────────────────────────────────────┤
│ 从站地址 [1]   模式 (RTU)(TCP)(自动)   ☑ 应答  延迟 [0]ms       请求 12 · 写 3 · 异常 0            │  ← 插件自己画的工具条
│ 地址    名称              值          HEX      类型       写                                       │
│ 0x0000  出水压力          1234        04D2     u16        ●                                        │
│ 0x0001  进水压力          5678        162E     u16        ●                                        │
│ 0x0002  瞬时流量          …           …        u16        ●                                        │
│ …                                                             （表格内部滚动，虚拟化）             │
├───────────────────────────────────────────────────────────────────────────────────────────────────┤
│ ［保持寄存器］［输入寄存器］［线圈］［离散输入］［报文］                                             │  ← 插件内部 tab
└───────────────────────────────────────────────────────────────────────────────────────────────────┘
├───────────────────────────────────────── 通信日志 ─────────────────────────────────────────────────┤
│ 12:01:03.221  RX  01 03 00 00 00 02 C5 CD                                    Modbus 请求 FC03     │
│ 12:01:03.224  TX  01 03 04 04 D2 16 2E 8A 3B                                 Modbus 应答 FC03     │
├───────────────────────────────────────── 发送区 ─────────────────────────────────────────────────┤
│ 发送内容 …                                                                        发送            │
└───────────────────────────────────────────────────────────────────────────────────────────────────┘
```

规则：

- **只在有绑定时出现**；无绑定时会话头「插件」菜单是唯一入口（绑定 / 解绑 / 打开插件管理）。
- 多协议 → 一行 tab；tab 右侧 `＋` 打开绑定菜单，`⟳` 重载该协议实例，`⏷` 折叠成一个 tab 条。
- 高度默认 **260pt**，可拖拽 **120–560pt**；窗口高度 < 720pt 时默认折叠，只留 tab 条。
- 未连接：面板照常显示（配置可改），会话头的 `未连接` 徽标已经说明状态，不再额外占一行。
- 面板状态存在 `SessionState`（运行期，不落盘）：`plugin_panel: {tab, open, height}`；
  `Session.plugins` 仍然只存绑定和插件自己的配置。
- 会话切换/删除时面板自然跟随，不再有"孤儿窗口"。

### 3.2 工具类：进右侧工具面板

```
工具 ▾
┌────────────────────────────┐
│ CRC 计算                    │
│ 校验和                      │
│ 进制转换                    │
│ …                           │
├────────────────────────────┤   ← 分隔线，下面是插件
│ 插件工具                    │
│   Modbus 寄存器表           │
│   水表协议解析              │
└────────────────────────────┘
```

- 选中后右侧栏整栏渲染插件 UI（自带滚动），不再弹窗；
- 工具类插件的按钮可以产生 `FillSend` / `SendNow` / `Status`，和内置工具一致；
- 插件被禁用时从列表里消失（沿用 `disabled_plugins`）。

## 4. 数据通路

```
通道线程 ──► SessionState.handle_rx ──► 日志(原始帧)
                                  └──► plugin_rx ──► 协议插件 RX
                                                      ├─ pass      （默认，原样保留）
                                                      ├─ consume   （日志标记"已处理"，可选隐藏原始帧）
                                                      └─ replace   （宿主用替换后的字节写日志）
会话发送 ──► send_bytes ──► 协议插件 TX ──► pass / modify / drop ──► 通道
插件主动发送 ──► host::send(session, bytes) ──► 宿主按普通发送处理（日志标注来源）
```

- **日志永远先记原始帧**（可配置插件是否"折叠"自己处理掉的帧），避免调试时看不到真实字节；
- 插件可以用新 import `host::emit(dir, bytes, tag)` 追加解析后的可视行（例如
  `RX  Modbus FC03 起始 0 数量 2 → 1234, 5678`）；
- TX 钩子的典型用途：主站模拟器自己造帧、给帧加 CRC、按协议分片；
- 从站模拟器主要用 RX + `host::send`，**不需要** TX 钩子也能工作；
- 时序：RX 在收到后 1 帧内处理（UI 线程，<16ms）；需要延时应答的（模拟慢设备）用 `tick`
  （50ms）排队，不在 RX 里 sleep；
- 重入规则：宿主调用插件期间禁止再调插件（`HostState.current` 已有防重入语义），
  插件回调 `host::send` 只是入队，不立刻回调。

## 5. ABI v2

`ABI_VERSION = 2`，宿主同时接受 `api: 1`（旧插件按协议类加载，无 TX 钩子）和 `api: 2`。

### 5.1 导出

```rust
// 协议类（签名微调：rx/tx 返回处理结果）
fn snp_protocol_rx(idx: u32, session: u64, ptr: u32, len: u32, peer_ptr: u32, peer_len: u32) -> i32;
fn snp_protocol_tx(idx: u32, session: u64, ptr: u32, len: u32) -> i32;
// 0 = 放行，1 = 丢弃/已消费，2 = 已用 host::replace 替换

// 工具类（新增）
fn snp_tool_ui(tool: u32) -> i64;                 // JSON UI 树，打包 (ptr<<32)|len
fn snp_tool_event(tool: u32, ptr: u32, len: u32); // UiEvent JSON
fn snp_tool_tick(tool: u32, now_ms: u64);
fn snp_tool_reset(tool: u32);                     // 可选：清空状态
```

### 5.2 新增宿主导入

| 名称 | 作用 |
|---|---|
| `emit(direction: i32, ptr, len, tag_ptr, tag_len)` | 往会话日志追加一行（方向 0=RX / 1=TX） |
| `replace(ptr, len)` | 替换当前正在处理的帧（仅 RX/TX 回调内有效，一次一个） |
| `session_info() -> i64` | 当前会话上下文 JSON：`{id, name, kind, connected}`（工具类也能调） |
| `status(ptr, len)` | 状态栏提示（替代现在复用 `log` 的做法） |

现有 `log / send / repaint / now_ms / save_config` 保留。

### 5.3 UI 节点扩展

保留现有 `vstack/hstack/label/dim/status/separator/button/checkbox/number/text_edit/combo/table`，
新增：

```json
{"type":"tabs","id":"main","items":[{"id":"hold","label":"保持寄存器","content":{…}}]}
{"type":"toolbar","items":[{"button":{…}},{"checkbox":{…}}]}
{"type":"table","id":"hold","select":"hr_sel",
 "columns":[{"title":"地址","width":70},{"title":"名称","width":120,"editable":true,"id":"name_*"},
            {"title":"值","width":90,"type":"number","id":"hr_*"},{"title":"HEX","width":70}],
 "rows":[{"id":"0","cells":["0x0000","出水压力",{"number":1234,"id":"hr_0"},"04D2"]}],
 "virtual":true}
{"type":"scroll","max_height":300,"content":{…}}
```

- `table` 支持列定义（宽度/对齐/可编辑/类型）、行 id、选中行、虚拟滚动；
- 现有 `table` 的 `{cells:[…]}` 写法继续兼容；
- 宿主渲染器 `ui_bridge` 按节点递归，未知节点降级为一行灰色文本（向前兼容）。

## 6. Modbus 从站 v2

### 6.1 配置

```rust
struct SlaveConfig {
    unit_id: u8,            // 1–247；0 = 只写不应答（广播）
    mode: Mode,             // Rtu / Tcp / Auto（TCP 上自动识别 RTU over TCP）
    base: u16,              // 起始地址，默认 0
    holding: Vec<u16>,      // 默认 100 个
    input: Vec<u16>,
    coils: Vec<bool>,
    discrete: Vec<bool>,
    names: HashMap<u16, String>,
    respond: bool,          // 暂停应答
    delay_ms: u16,          // 应答延时
    error_rate: u8,         // 随机返回异常码的比例（压测主站）
    vary: Vary,             // 静止 / 随机 / 斜坡（tick 更新 input 区）
    log: VecDeque<Frame>,   // 最近 200 条报文
}
```

### 6.2 功能

- FC 01 / 02 / 03 / 04 / 05 / 06 / 0F / 10，其余返回异常 01；
- 地址或数量越界 → 异常 02；写多个数量与字节数不符 → 异常 03；
- 广播（unit 0）只执行写操作，不应答；
- 粘包/半包：按 RTU 长度 + CRC 校验切片；TCP 上若整帧 CRC 成立按 RTU 处理，否则按 MBAP；
- 计数器：请求 / 写 / 异常 / CRC 错误 / 丢弃的帧；
- 每帧处理都写进插件自己的报文环形缓冲（供「报文」tab 显示，不影响主日志）。

### 6.3 界面

| tab | 内容 |
|---|---|
| 保持寄存器 | 地址、名称（可编辑）、值（拖动/双击）、HEX、类型（u16/i16/float32 成对）、写入开关 |
| 输入寄存器 | 同上，只读值 + 模拟来源（静止/随机/斜坡） |
| 线圈 | 32/64 个开关的紧凑网格，支持全选 ON/OFF |
| 离散输入 | 同上，只读 |
| 报文 | 时间、方向、从站、FC、起始、数量、结果（OK / 异常 02 / CRC 错），可清空 |

工具条：从站地址、模式、`☑ 应答`、延迟、`清零`、`随机填充`、`导入/导出 JSON`。

### 6.4 持久化

- 值变化即时 `host::save_config`（节流 300ms），会话重开不丢；
- 绑定信息仍在 `Session.plugins.config`，不用改数据模型；
- 导出/导入 JSON，便于把一套寄存器表贴给同事复现问题。

## 7. 宿主改造清单

| 文件 | 改动 |
|---|---|
| `crates/snp-plugin-abi` | `ABI_VERSION=2`；新导出常量；`ToolInfo` 加 `description`；rx/tx 返回码常量；新 UI 节点结构 |
| `crates/snp-plugin-sdk` | 新 helper：`ui::tabs/toolbar/table2/scroll/input/toggle`；`host::{emit, replace, session_info, status}` |
| `src/plugin/runtime.rs` | 工具实例（`HashMap<(plugin,tool), Instance>` 或复用 store + tool 索引）；`tool_ui/event/tick`；`rx/tx` 返回码解析与 replace 读取；v1 兼容 |
| `src/ui/plugin_ui.rs` | 删除 `plugin_windows` / `plugin_panels`；新增 `session_protocol_panel(ui, idx)`、`protocol_tabs`、`bind_menu` |
| `src/ui/tools_panel.rs` | `ToolPage` → `ToolSel { Builtin(ToolPage), Plugin{plugin, tool} }`；下拉加"插件工具"分组；插件分支渲染 `tool_ui` |
| `src/ui/state.rs` | `plugin_rx` 处理带返回值；`send_bytes` 走 TX 钩子；`plugin_panel` 状态字段 |
| `src/ui/mod.rs` | 会话视图插入面板；`Action::PluginBind/Unbind/PluginPanelToggle`；`has_active_work` 调整 |
| `src/plugin/ui_bridge.rs` | tabs / toolbar / table v2 / scroll 渲染；表格虚拟滚动 |
| `plugins/modbus_sim` | 按第 6 节重写，版本 0.2.0（api 2） |
| `docs/plugin-design.md` | 更新为 v2 描述 |

## 8. 兼容与发布

- 旧插件（`api: 1`）继续加载：按"协议类"处理，UI 直接嵌入会话面板，无 TX 钩子；
- 新插件 `api: 2`，宿主版本号从 0.1.0 → 0.2.0，`docs/plugin-design.md` 标注差异；
- 在线目录 `plugins/index.json` 的 `api` 字段保留，宿主按 manifest 的 `api` 判断；
- modbus_sim 0.1.0 → 0.2.0 同时发布，旧版本仍可安装（ABI 兼容层兜底）。

## 9. 里程碑

| 阶段 | 内容 | 验收 | 估时 |
|---|---|---|---|
| **M1 嵌入** | 去掉全局窗口，协议面板进会话（tab 行、折叠、拖拽高度、未连接徽标） | 绑定 Modbus 后不再弹窗；两个会话各自一块面板；小窗自动折叠 | 0.5–1 天 |
| **M2 工具类** | ABI tools 导出 + 工具面板分组 + 渲染；把「字节反转 / 编解码」改成插件示例 | 工具下拉出现插件工具，选中即渲染，能填充发送区 | 1–1.5 天 |
| **M3 Modbus v2** | 寄存器模型、5 个 tab、报文日志、异常/广播/延迟/模拟 | 主站工具能读到配置的值；改值立即生效；报文 tab 能看到请求与应答 | 2 天 |
| **M4 数据通路** | TX 钩子、RX 拦截/替换、`emit` 日志标注 | 主站插件能改写发送帧；日志能看到插件追加的解析行 | 1 天 |
| **M5 收尾** | 文档、示例、单测（ABI 兼容、表格渲染、Modbus 异常码）、CI 校验 | `cargo test` 全绿，插件 0.2.0 发布 | 0.5 天 |

> 建议先做 M1（改动最小、体验提升最直观），M3 与 M2 可并行；M4 视是否要"主站模拟器"再排。

## 10. 风险与对策

| 风险 | 对策 |
|---|---|
| 垂直空间被面板吃掉 | 默认 260pt + 可折叠 + 小窗口默认折叠；日志区最小高度设下限 |
| 每帧生成 JSON UI 的开销 | 只渲染激活 tab；`ui()` 结果按"内容签名"缓存，无变化则复用；表格虚拟滚动 |
| 大寄存器表卡顿 | 表格只渲染可见行；值编辑用 `DragValue`，避免每帧重建字符串 |
| ABI 破坏旧插件 | 宿主接受 api 1/2；v1 走无 TX 的兼容路径 |
| 插件在 RX 里阻塞 | 文档明确"RX 只做帧解析"，延时应答走 tick；宿主 fuel 限制保留 |
| 多协议同时绑定抢帧 | tab 顺序即处理顺序，文档写清；后续可加"互斥"标记 |

## 11. 待确认

1. 协议面板放在**会话头下方**（本方案）还是日志右侧竖栏？
2. 多协议用 **tab** 还是可折叠块（默认 tab）？
3. RX 被插件消费后，主日志是否仍显示原始帧？（建议：显示，但加"已处理"标记）
4. Modbus 默认规模：保持寄存器 100 个、从站地址 1，是否够用？要不要多 unit 模拟？
5. 是否把内置「字节反转 / 编解码」迁成工具类插件，作为 ABI 的活示例？
