"""内置插件注册表：与磁盘目录一致性 + 打包（PYZ）环境下的发现行为。

背景：PyInstaller 打包后内置插件模块位于 PYZ 归档内，磁盘上
`<_MEIPASS>/serial_net_tool/plugins/<id>/` 只有分发的 plugin.json，没有
`__init__.py`。因此内置插件必须按注册表发现，不能依赖文件系统扫描
（否则表现为"打包后插件为空"）。
"""
import os

from serial_net_tool import plugins as plugins_pkg
from serial_net_tool.core.plugin_manager import PluginManager, builtin_plugin_ids


def _dirs_on_disk() -> set:
    """plugins/ 下含 __init__.py 的子目录（即真实存在的内置插件）。"""
    base = os.path.dirname(os.path.abspath(plugins_pkg.__file__))
    out = set()
    for name in os.listdir(base):
        path = os.path.join(base, name)
        if os.path.isdir(path) and os.path.exists(os.path.join(path, "__init__.py")):
            out.add(name)
    return out


def test_registry_matches_directories():
    """新增/删除内置插件目录时，必须同步更新 plugins/__init__.py 的 BUILTIN。"""
    assert set(builtin_plugin_ids()) == _dirs_on_disk()


def test_registry_non_empty_and_unique():
    ids = builtin_plugin_ids()
    assert ids, "内置插件注册表为空"
    assert len(ids) == len(set(ids)), f"注册表存在重复: {ids}"


def test_discover_does_not_depend_on_filesystem(qt_app, tmp_config, monkeypatch):
    """模拟打包布局：文件系统上找不到任何插件目录/文件，仍应发现全部内置插件。"""
    monkeypatch.setattr(os.path, "isdir", lambda _p: False)
    monkeypatch.setattr(os.path, "exists", lambda _p: False)

    mgr = PluginManager(tmp_config)
    mgr.discover()

    found = {p["id"] for p in mgr.plugins}
    assert found == set(builtin_plugin_ids())
    assert all(p["error"] is None for p in mgr.plugins), [
        (p["id"], p["error"]) for p in mgr.plugins if p["error"]
    ]
    # 每个内置插件都应有可用的入口
    assert all(callable(p["widget_factory"]) for p in mgr.plugins)


def test_discover_builtins_have_metadata(qt_app, tmp_config):
    """内置插件应带名称与类型；有 plugin.json 的应带上版本等信息。"""
    mgr = PluginManager(tmp_config)
    mgr.discover()
    by_id = {p["id"]: p for p in mgr.plugins}
    assert by_id["reverse"]["name"]  # manifest 提供 name（模块属性优先）
    assert by_id["reverse"]["tool_type"] == "dock"
    assert by_id["codec_tool"]["tool_type"] == "window"
    assert by_id["modbus_tool"]["name"] == "Modbus"
