# 译 · TransNative for Windows

Windows 版本的 [trans-native](https://github.com/ultravires/trans-native)：用 Rust 和 Win32 原生 API 实现的托盘常驻翻译工具。无 Electron、无 WebView、无运行时依赖，单个约 347 KB 的 exe，空闲内存约 16 MB。

## 功能

- **划词翻译 `Ctrl+Alt+D`** — 选中任意文本后按下，模拟复制读取选区并弹出浮层；原剪贴板内容（文本、图片、文件列表等内存格式）会自动还原。
- **翻译剪贴板 `Ctrl+Alt+S`** — 直接翻译剪贴板文本。
- **输入翻译 `Ctrl+Alt+A`** — 带输入框的面板，`Enter` 或点击「翻译」按钮翻译，`Shift+Enter` 换行；输入内容一旦修改，旧译文立即清空，按 `Enter` 重新翻译。
- **浮层交互** — 识别文本与译文较长时可滚轮上下滚动查看；`Esc` 关闭，`Ctrl+C` 复制译文（无选区时复制全文），点击 × 关闭，失焦自动隐藏，可拖动。
- **设置** — 托盘右键「设置…」可自定义三个快捷键（点击后直接按新组合键，`Delete` 恢复默认），并选择重新打开面板时是否保留上次的输入与译文。
- **托盘菜单** — 双击唤出输入框；右键切换目标语言、翻译服务、设置、开机启动，打开配置目录，查看快捷键，退出。
- 深色模式跟随系统、Per-Monitor V2 DPI、圆角窗口、无闪烁双缓冲绘制。

## 翻译服务

无需 API Key，三路自动失败转移：

| 服务 | 端点 |
|---|---|
| google | `clients5.google.com/translate_a/t?client=dict-chrome-ex` |
| google-alt | `translate.googleapis.com/translate_a/single` (gtx) |
| mymemory | `api.mymemory.translated.net` |

语言自动检测；目标语言支持 `zh-CN` `zh-TW` `en` `ja` `ko` `fr` `de` `es` `ru` `pt` `it`。

## 构建

需要 Rust 1.9x（`x86_64-pc-windows-msvc`）与 Visual Studio（提供 MSVC 链接器与 `rc.exe`）。

```powershell
cargo build --release
# 产物：target\release\trans-native-win.exe
```

`build.rs` 会自动定位 `rc.exe`，把 `res/app.manifest`（Per-Monitor V2 DPI、UTF-8 代码页、Win10/11 兼容性声明）编译进可执行文件。

## 命令行（隐藏模式）

```powershell
trans-native-win.exe --translate "Hello, world!"
"你好世界" | trans-native-win.exe --translate --to en -v
```

选项：`--to <语言>`、`--provider google|google-alt|mymemory|auto`、`--verbose`、`--help`、`--version`。
二进制为 GUI 子系统，输出通过 `AttachConsole` / 重定向句柄写出，因此在管道或重定向中最可靠。

## 配置与日志

- 配置：`%APPDATA%\TransNativeWin\config.json`
  - `target` / `provider`：目标语言、翻译服务
  - `hotkey_selection` / `hotkey_panel` / `hotkey_clipboard`：三个全局快捷键，如 `"Ctrl+Alt+D"`
  - `restore_last`：重新打开面板时是否保留上次输入与译文（默认 `true`）
- 日志：`%APPDATA%\TransNativeWin\app.log`（记录热键注册结果与异常，超过 256 KB 自动轮转）
- 开机启动由注册表 `HKCU\...\Run` 管理，可在托盘菜单中切换。

## 结构

| 文件 | 作用 |
|---|---|
| `src/main.rs` | 入口、CLI 分流 |
| `src/app.rs` | 消息循环、托盘、热键、任务调度 |
| `src/panel.rs` | 输入翻译面板 |
| `src/overlay.rs` | 划词 / 剪贴板翻译浮层 |
| `src/clipboard.rs` | 模拟 Ctrl+C 读取选区并还原剪贴板 |
| `src/trans.rs` | 翻译管线、分块、失败转移 |
| `src/http.rs` | WinHTTP 封装（系统代理） |
| `src/lang.rs` | 语言检测与目标语言解析 |
| `src/ui.rs` | 主题、字体、图标、快照 |
| `src/win.rs` | 剪贴板、DWM、控制台等小工具 |
| `src/config.rs` | 配置读写、开机启动 |

## 取舍

相对 macOS 版本，按 Windows 现状有意省去 OCR 截屏翻译与本地模型（体积 / 内存 / 启动速度与目标冲突），保留「热键 → 选区或剪贴板 → 浮层译文」这一核心闭环，全部通过系统组件实现，无第三方运行时。

## License

MIT
