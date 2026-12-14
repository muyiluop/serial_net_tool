# 串口与网络调试工具 · Rust 重构版

[![release](https://img.shields.io/github/v/release/muyiluop/serial_net_tool?label=release&color=2dd4bf)](https://github.com/muyiluop/serial_net_tool/releases/latest)

用 Rust 重写的串口/网络调试工具，功能对标原 Python + PySide6 版本（`D:\projects\workbuddy\serial_net_tool`）：
多会话串口 / TCP / UDP / MQTT 收发、结构化通信日志、CRC 与校验和工具、自动回复、
报文记录、Modbus 报文构造与解析，以及中英文界面和深/浅色主题。

- GUI：`egui` / `eframe`（纯 Rust，单可执行文件，无 WebView、无 Python 运行时）
- 串口：`serialport`
- 网络：标准库 `std::net`（TCP 客户端/服务端、UDP 单播/广播/组播）
- MQTT：`rumqttc`（含 TLS / 遗嘱 / 自动重连）
- 配置：`serde_json`，**直接复用原版 `~/.serial_net_tool/config.json`**

![深色主题](docs/screenshot-dark.png)

![浅色主题](docs/screenshot-light.png)

| 紧凑窗口：工具面板自动让位，字段改为 2 列 | 折叠为图标栏：最窄也能完整收发 |
|---|---|
| ![紧凑布局](docs/screenshot-compact.png) | ![图标栏](docs/screenshot-rail.png) |

## 下载

预编译的 Windows x64 便携版见 [Releases](https://github.com/muyiluop/serial_net_tool/releases/latest)：

- `serial_net_tool-vX.Y.Z-windows-x64.zip`：`serial_net_tool.exe` + README + LICENSE，解压双击即用；
- `SHA256SUMS.txt`：上面文件（及 exe）的 sha256，可 `Get-FileHash` 校验。

单文件、无需安装、不依赖 .NET / VC 运行库 / Python。首次启动会在
`%USERPROFILE%\.serial_net_tool\` 建配置目录，可直接沿用 Python 原版的 `config.json`。

## 快速开始（从源码）

```bash
cargo run --release          # 启动 GUI
cargo test                   # 56 个测试（50 单元 + 6 通道集成）
cargo build --release        # 产物：target/release/serial_net_tool.exe
```

要求 Rust 1.85+（`edition = "2024"`，当前使用 1.92 验证）。
仓库内 `.cargo/config.toml` 配置了清华 TUNA 稀疏索引镜像；如使用官方 crates.io，删除该文件即可。

**中文字体**：egui 内置字体不含 CJK，启动时会按下列顺序加载系统字体（找到即用）：
`simhei.ttf` → `Deng.ttf` → `msyh.ttc` → `simsun.ttc` → macOS PingFang → Linux Noto/文泉驿。
若系统无任一字体，界面仍可运行但中文会显示为方框。

## 响应式布局

窗口尺寸变化时界面自动重排（而不是简单压缩），关键规则：

- **配置方式**：连接参数改为模态弹框（按类型分组、1–5 列自适应），主界面只保留标题、
  参数摘要和状态，把纵向空间全部留给日志与发送区。
- **工具条**：日志与发送区默认单行，窄窗口自动换行；次要操作（暂停/清空/导出/换行/记录/文件）
  改为图标按钮，鼠标悬停显示说明，显著降低占用高度。
- **日志面板**：与协议插件**共用标签页**（`通信日志` + 已绑定的协议插件，没有插件时就只有一个日志页），
  两者不再各占一块高度；工具条并为单行（显示模式 / 时间戳 / 自动滚动 / 图标操作 / 搜索），
  收发筛选与日志上限收进「…」；日志行右侧对齐显示对端地址、MQTT 主题等上下文，正文保持干净。
- **发送区**：窗口较矮（<700pt）或较窄（<620pt）时切换为紧凑单行布局，发送框同步缩短；
  发送卡片按内容自适应高度并贴住会话区底部，不再预留空白。
- **会话侧栏**：窗口 <860pt 启动时自动折叠为 56pt 图标栏，折叠/展开按钮使用面板图标
  （不是返回箭头），也可在「视图 → 会话」中切换；
  打开 / 重命名 / 删除等操作统一走右键菜单，不再占用侧栏底部空间。
- **工具面板**：窗口 <1040pt 时自动隐藏，把空间让给收发区；可从「视图 → 工具面板」重新打开。
- **状态栏**：窄窗口隐藏编码/主题标签，超长状态消息自动省略。

## 功能对照

| 能力 | Python 原版 | Rust 版 |
|---|---|:--:|
| 多会话（串口/TCP客户端/TCP服务端/UDP/MQTT） | ✅ | ✅ |
| 串口参数（波特率/数据位/校验/停止位/流控、热插拔枚举） | ✅ | ✅ |
| TCP 客户端、TCP 服务端（多客户端 + 定向发送） | ✅ | ✅ |
| UDP 单播 / 广播 / 组播 | ✅ | ✅ |
| MQTT 发布/订阅/QoS/保留/遗嘱/退避重连 | ✅ | ✅ |
| 粘包重组（none / timeout / delimiter / length_prefix） | ✅ | ✅ |
| ASCII / HEX 收发、定时发送、文件分块发送 | ✅ | ✅ |
| 结构化日志（限长、方向筛选、暂停、搜索高亮、换行） | ✅ | ✅ |
| 接收碎片合并、跨包多字节字符解码（中文不乱码/不拆行） | ❌ | ✅ |
| 日志导出 TXT / CSV / Hex dump | ✅ | ✅（时间范围筛选未实现） |
| CRC8/16/32 | ✅ | ✅（插件 `checks`，6 种预设） |
| 校验和 SUM8/SUM16/XOR/LRC | ✅ | ✅ |
| 进制转换、字符串↔Hex、字节序交换、Hex 转文件 | ✅ | ✅ |
| 自动回复（精确/包含/前缀/正则 + 延时/限频 + 导入导出） | ✅ | ✅ |
| 报文记录（命名/模式/持久化/一键填入或发送） | ✅ | ✅ |
| Modbus RTU/TCP 报文构造 | ✅ | ✅ |
| Modbus 响应解析、异常码提示 | ✅ | ✅（新增独立解析页） |
| 中/英切换、深/浅色/跟随系统 | ✅ | ✅ |
| 配置导入/导出、会话持久化 | ✅ | ✅ |
| 隐私遥测（默认关闭、本地计数、查看/清除） | ✅ | ✅ |
| 插件发现/SDK（Python 模块动态加载） | ✅ | ⚠️ 改为内置页面 + 启用/禁用 |
| Modbus 从站模拟（动态点表 / 值生成 / 事件规则） | ✅ | ✅（插件 `modbus_sim` 0.3） |
| Modbus 主站轮询 | ✅ | ❌ 未移植（见「已知差异」） |

## 架构

```
src/
  main.rs              桌面入口（窗口、字体、主题初始化）
  lib.rs               库入口（便于集成测试）
  model.rs             会话类型/状态/订阅模型（与 Python JSON 结构兼容）
  config.rs            配置读写（~/.serial_net_tool/config.json）
  packet.rs            粘包重组（4 种模式）
  logs.rs              有界日志存储与 TXT/CSV/Hex 导出
  autoreply.rs         自动回复规则引擎（校验/匹配/限频）
  records.rs           报文记录持久化
  tools/
    crc.rs             通用 CRC + 6 种预置算法
    check.rs           SUM8/SUM16/XOR/LRC
    conv.rs            进制/字节序/字符串↔Hex
    modbus.rs          RTU/TCP 帧编解码、PDU 构造、异常码
  channel/
    mod.rs             通道句柄、命令/事件枚举、线程模型
    serial.rs          串口线程（读写 + 命令轮询）
    tcp.rs             TCP 客户端 / 服务端（多客户端注册表）
    udp.rs             UDP（组播加入、广播）
    mqtt.rs            MQTT（tokio 运行时 + rumqttc 事件循环）
  ui/
    mod.rs             主窗口布局（菜单/侧栏/中央/工具栏/状态栏）
    state.rs           会话运行态（日志、发送、定时、文件、MQTT、事件轮询）
    params.rs          表单模型 ↔ 会话配置
    config_form.rs     按会话类型渲染配置表单
    send_recv.rs       日志视图 + 发送区（虚拟化渲染、搜索高亮）
    mqtt_panel.rs      发布/订阅/遗嘱
    tools_panel.rs     10 个工具页
    dialogs.rs         新建/重命名/设置/导出/插件/确认
    telemetry.rs       匿名计数
    widgets.rs         通用小组件
tests/channels.rs      真实 socket 的通道集成测试
```

### 线程与事件模型

每个会话一个（TCP 服务端为 N+1 个）I/O 线程，UI 线程永不阻塞：

```
UI ──ChannelCommand──▶ I/O 线程 ──ChannelEvent──▶ UI（每帧 drain）
        Send/Close/Subscribe/...      Status/Data/Error/Log/Peers/Subscriptions
```

- 粘包重组在 I/O 线程内完成，UI 只收到已切分的帧。
- UI 每 40ms 重绘一次（有活动连接/定时发送时），空闲时 250ms。
- TCP 服务端维护 `peer -> TcpStream` 注册表，支持「全部/指定客户端」发送。
- MQTT 使用独立 tokio 运行时；断线后指数退避重连并自动恢复订阅。

### 配置兼容

直接读取 Python 版配置，字段名保持一致（`sessions[].cfg`、`autoreply_rules`、
`packet_records`、`disabled_plugins`、`log_*` 等）。因此可以：

```bash
# 用 Rust 版打开原版历史会话/规则/报文记录
cargo run --release
```

配置文件位置：`%USERPROFILE%\.serial_net_tool\config.json`（Linux/macOS 为 `~/.serial_net_tool/`）。
遥测数据单独存于同目录 `telemetry.json`，默认关闭。

## 菜单

菜单只保留「没有其它入口」的操作，避免与界面按钮、设置弹框重复：

| 菜单 | 内容 | 为什么放在这里 |
|---|---|---|
| 文件 | 新建会话 `Ctrl+N`、导入配置、导出配置、退出 | 配置是文件级操作，只在这里出现 |
| 视图 | 会话、工具面板 | 纯粹的面板显示开关，侧栏/工具面板自身仍保留折叠与关闭按钮 |
| 工具 | 设置 `Ctrl+,`、插件管理 | 主题、语言、编码、隐私统计统一收进「设置」弹框 |

- 主题：状态栏右下角的「主题: …」可直接点击循环切换（深色 → 浅色 → 跟随系统），
  需要精确选择时用设置弹框；
- 语言：只在设置弹框中切换；
- 原「视图」里平铺的主题/语言列表和「工具 → 编解码工具」（等于打开右侧工具面板）已移除。

![菜单](docs/screenshot-menus.png)

## 快捷键

| 快捷键 | 功能 |
|---|---|
| `Ctrl+N` | 新建会话 |
| `Ctrl+,` | 打开设置 |
| `Ctrl+Enter` | 发送当前内容 |
| `Ctrl+L` | 清空日志 |
| `Ctrl+F` | 聚焦日志搜索 |
| `Ctrl+E` | 打开日志导出 |

除新增的 `Ctrl+N` / `Ctrl+,` 外与原版一致；全部全局生效，无需先聚焦具体控件。

## 插件

插件是**运行期加载的 wasm 模块**（wasmtime），分两类，同一个插件可以同时提供两类能力：

| 类别 | 注册方式 | 出现在哪 | 例子 |
|---|---|---|---|
| **协议类** | `snp_register` 里的 `protocols` | 会话头部「插件」绑定 → **会话内标签页**（与「通信日志」并排） | Modbus 从站模拟器 |
| **工具类** | `snp_register` 里的 `tools` | 右侧「工具」下拉，与内置工具**平铺在一起** | 校验工具、Hex 字节工具 |

一个插件可以注册多个工具——比如 `checks` 插件同时提供「CRC 计算」和「校验和」，
`hexlab` 同时提供「字节反转」和「编解码」。

- **安装**：`工具 → 插件管理` 里选本地 zip，或配置在线目录地址后拉取 `index.json`；
- **目录**：`%USERPROFILE%\.serial_net_tool\plugins\<id>\`（`manifest.json` + `plugin.wasm`）；
- **协议面板**：绑定后作为「通信日志」旁边的标签页出现（不再弹全局窗口，也不再单独占一块高度），参数随会话保存；
- **权限**：插件没有文件/网络权限，收发都走宿主：RX 由宿主转发、插件可应答，TX 走正常发送路径
  （日志标 TX、统计计入）；工具类插件可把结果「填入发送区」（`snp.fill_send`）；
- **示例**：
  - `plugins/modbus_sim` —— Modbus RTU/MBAP 从站，FC 01/02/03/04/05/06/0F/10；
    **动态点表**（Bool/Int16/UInt16/Int32/UInt32/Float32/Float64 + AB/BA/ABCD/CDAB/BADC/DCBA 字节序，
    一个点位可占 1–4 个寄存器），**值生成器**（积分/斜坡/正弦/随机/计数/跟随）与
    **事件规则**（触发 + 表达式条件 + 动作），可模拟「开泵→液位上涨→到上限自动停泵」这类设备行为；
    未定义地址读回 0，支持异常码、广播与应答延时；
  - `plugins/checks` —— CRC（6 种预设）与 SUM8/SUM16/XOR/LRC；
  - `plugins/hexlab` —— 字节反转/16 位交换/位反转，Base64、URL、JSON 编解码。

| 插件管理 | Modbus 从站：点表卡片 + 事件规则（插件在前，日志永远最后） |
|---|---|
| ![插件管理](docs/screenshot-plugin-manager.png) | ![Modbus 从站面板](docs/screenshot-plugin-panel.png) |

点位、值生成器、规则都在弹框里编辑（× 或 Esc 关闭，点遮罩不关闭）：

![点位编辑弹框](docs/screenshot-plugin-edit.png)

工具下拉里，插件工具和内置工具并列（没有单独分组）：

![工具插件](docs/screenshot-tool-plugins.png)

开发插件（独立 crate，不依赖宿主源码）：

```bash
rustup target add wasm32-wasip1
cargo new --lib my_plugin      # crate-type = ["cdylib"]
cargo build --release --target wasm32-wasip1
# 把 manifest.json + plugin.wasm 打成 zip 即可安装
```

接口、manifest 格式、JSON UI 节点（`tabs` / `card` / `flow` / `modal` / `text_area` / 表格勾选单元格）
见 [docs/plugin-design.md](docs/plugin-design.md)。

### 插件发布（CI）

`.github/workflows/plugins.yml` 在 `rust` 分支上、改动 `plugins/**`（或插件 SDK、打包脚本）时自动：

1. 用 `wasm32-wasip1` 编译每个插件；
2. 打包成 `<id>-<version>.zip`（manifest + wasm + 可选图标），上传到 Release `plugins`；
3. 生成并提交 `plugins/index.json`，下载地址指向 Release 资产。

应用默认的在线目录就是
`https://raw.githubusercontent.com/muyiluop/serial_net_tool/rust/plugins/index.json`。
发新版本只要改 `plugins/<id>/manifest.json` 里的 `version` 再推送即可。

本地预演：`python tools/ci/package_plugins.py`（产物在 `dist-plugins/`，index 写入 `plugins/index.json`）。

## 网络代理

取在线目录、下载插件包这类 HTTP 请求会**自动使用系统代理**，不需要在应用里再填一遍：

1. 环境变量 `HTTPS_PROXY` / `HTTP_PROXY` / `ALL_PROXY`（大小写均可）；
2. Windows「设置 → 网络和 Internet → 代理」里的手动代理（注册表 `Internet Settings`，
   支持 `http=…;https=…` 这种按协议分开的写法）；
3. 只配了自动配置脚本（PAC）时，会尽力从脚本里取第一个 `PROXY host:port`。

`NO_PROXY` / `ProxyOverride` 里列出的主机（含 `<local>`、`127.*`、`192.168.*`）走直连。
插件管理窗口会显示当前识别结果，例如「网络代理：http://127.0.0.1:7897（Windows 系统代理）」。
代理只在 HTTP 出站请求上生效；串口、TCP/UDP、MQTT 是原始套接字，仍然直连。

实现见 [`src/net.rs`](src/net.rs)，请求走的是 `ureq` 的 CONNECT 隧道（HTTP/HTTPS 都适用）。

## 测试

```bash
cargo test
```

- 50 个单元测试：CRC 参考向量（CRC-16/MODBUS 0x4B37、CRC-32 0xCBF43926 等）、
  校验和、字节序、Modbus RTU/TCP 帧、粘包重组、日志导出、自动回复、配置/记录持久化、
  插件加载（含真实 wasm 端到端）、代理识别（注册表/PAC 解析、CONNECT 隧道）。
  另有 2 个需要手动运行（`--ignored`）：线上目录抓取、本机代理识别。
- 6 个集成测试：真实 UDP 收发、UDP 固定端口接收、TCP 服务端多客户端与定向发送、
  TCP 客户端回环、连接失败上报、分隔符拆包。

UI 冒烟（Windows，可选）：`tools/capture.ps1` 启动并截图窗口，`tools/click.ps1` 模拟点击；
本次开发即用它们完成端到端验证（打开 UDP 组播会话 → 收发包 → 日志/统计正确）。

## 发版（CI）

`.github/workflows/release.yml`：推 `v*` 标签（或在 Actions 里手动填标签）时，在
`windows-latest` 上构建，产出 `serial_net_tool-<tag>-windows-x64.zip` 与 `SHA256SUMS.txt`，
发布为 GitHub Release 并标记 latest：

```bash
# 1. 改 Cargo.toml 里的 version
# 2. 提交后打标签推送
git tag v0.1.0
git push origin v0.1.0
```

工作流第一步就校验「标签 == v + Cargo 版本」，不一致直接失败，避免版本号和产物对不上；
Release 说明自动附带提交列表，构建产物也留一份 Actions artifact（7 天）便于排查。
插件包走另一条流水线，见上面的「插件发布（CI）」。

## 已知差异 / 未移植

1. **Modbus 主站轮询**（`engine.py`、`register_map.py`）未移植：Rust 版提供报文构造器、
   帧解析器，以及插件形式的**从站模拟**（点表 + 值生成器 + 事件规则，见 `plugins/modbus_sim`）；
   主站轮询仍可作为下一步。
2. **插件动态加载**：Rust 版改为 **wasm 运行期加载**（wasmtime），插件可在线安装、
   不依赖宿主源码；Python 的模块扫描/SDK 不再适用，内置扩展（字节反转、编解码）仍是工具页。
   插件接口与示例见 [docs/plugin-design.md](docs/plugin-design.md) 和 `plugins/modbus_sim`。
3. **日志导出时间范围**：保留了 TX/RX 与时间戳/方向开关，未实现起止时间选择。
4. **串口能力受 `serialport` 限制**：不支持 Mark/Space 校验与 1.5 停止位
   （界面仍保留选项，打开时分别退化为 None / 1 位）；原版由 pyserial 支持。
5. **遥测**：仅本地计数，不联网；与 Python 版一致默认关闭。
6. **界面细节**：egui 无原生 Dock/多窗口机制，工具面板为可拖拽宽度的右侧栏，
   窗口型工具改为工具页；整体布局与原版一致（左会话、中收发、右工具、底状态栏）。

## 开发脚本

`tools/capture.ps1`、`tools/click.ps1` 是 Windows 下的 UI 截图/点击辅助脚本（仅开发用，
依赖 user32 DPI 感知，用于自动化冒烟与截图）。示例配置见 `testdata/config_demo.json`。

## 图标

**应用图标**（exe / 任务栏 / 窗口标题栏）：青绿圆角方块 + 白色双向箭头，源文件
`assets/icon.png`（256）与 `assets/icon.ico`（16/24/32/48/64/128/256 逐尺寸渲染），
由 `python tools/make_icon.py` 生成。`build.rs` 用 `winresource` 把 `.ico` 编进 exe
（资源管理器/任务栏/Alt+Tab 取的就是它），`main.rs` 用同一份 PNG 设置窗口图标；
改图标只需重跑脚本再编译。

**界面图标**：工具条与会话类型图标使用 [Lucide](https://lucide.dev) 的 SVG 图标（ISC 许可），
内嵌于 `assets/icons/`，许可证见 [assets/icons/LICENSE](assets/icons/LICENSE)；
SVG 线条统一归一化为白色，运行时由 `egui_extras` 的 SVG 加载器渲染并用主题色 tint：
深色主题使用更亮的灰（约 `#c3c9d0`），浅色主题使用正文灰，选中态使用强调色。

## 连接配置

连接参数通过模态弹框编辑（保存 / 保存并连接 / 取消；Esc 或关闭按钮退出，点击遮罩不会关闭以防误触）：

- 新建会话：选类型与名称后直接弹出配置框，保存才创建，取消则放弃；
- 会话头部齿轮按钮打开配置；已连接时禁用并提示先断开；
- 点击「打开」但配置不合法时自动弹框，保存后连接；
- MQTT 的发布/订阅/遗嘱仍在主界面的可折叠「MQTT 设置」面板中（方案 A）。

![连接配置弹框](docs/screenshot-config-dialog.png)

详细设计与交互见 [docs/config-dialog-plan.md](docs/config-dialog-plan.md)。

## 许可

与原项目保持一致（开源）。原版实现见 `D:\projects\workbuddy\serial_net_tool`。


