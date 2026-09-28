"""插件包：内置插件目录。第三方插件可放到同结构的用户目录由 PluginManager 加载。

`BUILTIN` 是内置插件注册表 —— PluginManager 依据它发现内置插件。

为什么不直接扫描目录：打包（PyInstaller）后模块位于 PYZ 归档内，磁盘上
`<_MEIPASS>/serial_net_tool/plugins/<id>/` 只有随包分发的数据文件（plugin.json），
**没有 `__init__.py`**。因此基于文件系统的扫描在打包版里会得到空列表，
表现为"打包后插件为空"。显式注册表在源码与打包环境下行为一致。

新增内置插件时：
1) 建立 `plugins/<id>/__init__.py`（可选 `plugin.json`）；
2) 在下方 `BUILTIN` 中登记 id。
`tests/test_plugin_registry.py` 会校验注册表与目录完全一致，防止漏登记。
"""

BUILTIN = (
    "codec_tool",
    "modbus_tool",
    "reverse",
)
