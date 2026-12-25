# StarSpectrum — PC 音乐频谱可视化（对标 LFSK Star）

桌面氛围音乐频谱可视化工具，支持 **Windows（WASAPI 内录优先）** 与 **macOS 通用版（Intel + Apple Silicon Universal）**。全部音频均在本地实时处理，不录制、不上传，无需强制安装虚拟声卡。

## 核心特性

- **双音源零虚拟声卡采集**
  - **Windows**：`WASAPI Loopback` 原生系统音频内录 + 麦克风设备枚举
  - **macOS 14.2+**：`CoreAudio Process Tap` 原生全局音频内录（仅需系统音频录音权限）
  - **macOS 13.0–14.1**：自动回退 `ScreenCaptureKit` 音频流捕获
  - **内置测试节拍（调试用）**：无音频播放时可离线调色
- **低延迟本地 DSP**：2048 点 Hann 窗 `rustfft` + 对数频段映射 + 噪声底门限 + 软限幅防爆音（`tanh`）+ 非对称平滑（快启慢收）+ 静音自动衰减
- **双窗口架构**
  - **主频谱窗**：无边框、可透明悬浮、置顶、自由缩放 / 锁定长条比例、多屏拖动、镜像 / 180° 翻转适配外接长条屏，悬停浮出快捷控制胶囊
  - **调色与设置窗**：独立暗色控制面板，实时 60fps 预览所有配色、效果参数与预设，不遮挡长条频谱画面
- **全自定义配色与预设**
  - 柱状主色、横向渐变副色、峰值高亮色
  - 粒子单色 / 渐变（支持按生命周期或频段映射）
  - 背景纯色（含不透明度） / 透明悬浮模式
  - 内置 6 套高质感预设 + 保存 / 加载 / 删除 / JSON 导入导出全套预设
- **效率与系统集成**
  - 系统托盘菜单（含「关闭鼠标穿透」安全恢复项）
  - 开机自启并恢复上次配置与窗口位置（多屏热插拔防丢屏保护）
  - 默认全局快捷键：`CommandOrControl+Shift+V`（显示/隐藏）、`CommandOrControl+Shift+A`（切换音源）

## 开发与构建

### 前置条件
- Node.js 20+
- Rust (`stable`)
- macOS 构建需 Xcode Command Line Tools；Windows 构建需 MSVC Build Tools 与 WebView2

### 安装与运行测试

```bash
npm install
npm test
npm run build
cargo test --manifest-path src-tauri/Cargo.toml
```

### 本地开发

```bash
npm run tauri dev
```

### 打包 macOS Universal（Intel + Apple Silicon）

```bash
rustup target add x86_64-apple-darwin aarch64-apple-darwin
npm run tauri build -- --target universal-apple-darwin --bundles app,dmg
```

验证通用架构：

```bash
lipo -info src-tauri/target/universal-apple-darwin/release/bundle/macos/StarSpectrum.app/Contents/MacOS/star-spectrum
# 应输出: Architectures in the fat file: ... are: x86_64 arm64
```

### 打包 Windows（.msi + .exe）

在 Windows 机器上运行（或通过 `.github/workflows/build-release.yml` 自动构建）：

```bash
npm run tauri build -- --bundles msi,nsis
```

## macOS 首次使用与 Apple Silicon 权限说明

- **务必拖入「应用程序」目录后再打开**：直接在 `.dmg` 挂载盘或下载目录运行会触发 macOS App Translocation，导致每次启动随机更换路径并重复弹窗请求权限。
- 未公证版本首次打开前，可在终端执行一次移除隔离标记：
  ```bash
  xattr -cr /Applications/StarSpectrum.app
  ```
- 若仍因 ad-hoc 签名在系统更新/重装后反复请求权限，可在「钥匙串访问 → 证书助理 → 创建证书」生成一个本地自签名代码签名证书（例如 `LocalDevCert`），再重签一次以固定 TCC 身份：
  ```bash
  codesign --force --deep --sign "LocalDevCert" --entitlements src-tauri/Entitlements.plist /Applications/StarSpectrum.app
  ```
- 使用 **系统音频内录** 时，macOS 14.2+ 仅需授予「系统音频录音」权限（不再误触「录屏」权限）；macOS 13–14.1 会自动回退到 ScreenCaptureKit。
- 使用 **麦克风** 时，需授予麦克风权限。所有音频仅在内存环形缓冲区实时计算 FFT，绝不落盘或联网。
- **鼠标穿透**：可通过主窗口悬停工具栏或「调色与设置 → 窗口与预设」开启，随时可从顶部菜单栏托盘图标中的「切换鼠标穿透 (开启/关闭)」恢复操作。
