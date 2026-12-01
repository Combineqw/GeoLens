# geolens-android（第三阶段）

当前只是骨架：主工程把它 `exclude` 在 workspace 之外，不参与 `cargo build`，
以免在没装 Android SDK / NDK 的机器上把主干构建拖红。

## 为什么第一阶段就把这个目录留出来

`geolens-core` 与 `geolens-ui` 从第一天起就遵守两条约定，安卓端因此可以“零改动接入”：

1. **内核不知道自己在哪个平台**：没有任何路径、没有任何字体文件假设；
2. **数据目录由外部注入**：`GeoLensApp::new(cc, Option<PathBuf>)`，
   Windows 传 `%APPDATA%\GeoLens`，安卓传 `filesDir`。

## 第三阶段的施工清单

### 1. 准备工具链

```bash
rustup target add aarch64-linux-android armv7-linux-androideabi
cargo install cargo-ndk cargo-apk
```

需要 Android SDK（`ANDROID_HOME`）与 NDK（`ANDROID_NDK_HOME`，建议 r26+）。

### 2. 入口

`android-activity` 的 `NativeActivity` 拿到窗口后，把 `eframe` 的 `glow` 后端接到同一个
EGL 上下文。关键点只有三条：

* `eframe::NativeOptions { renderer: eframe::Renderer::Glow, .. }`；
* 每帧把 `RawInput.screen_rect` 按真实像素密度设置（`pixels_per_point` 与系统密度一致，
  否则 26~30dp 的吸附半径会算错，手机端会“拖不准”）；
* `AndroidApp::on_window_redraw` 里驱动一帧，不要自己在别的线程刷。

### 3. 存档目录

```rust
// 伪代码：第三阶段真实实现
let files_dir = ndk_context::android_context().vm().cast::<JNIEnv>()...  // 取 filesDir
let app = geolens_ui::GeoLensApp::new(&cc, Some(files_dir));
```

### 4. 触控手感（重点核对项）

| 项 | 期望 |
|---|---|
| 吸附半径 | `Breakpoint::Compact` → 28dp（`layout.rs`） |
| 拖拽热区 | 句柄外 1.8 倍半径内都能抓住（`board.rs`） |
| 磁吸 | 靠近关键点自动吸住 + 水波纹（`Session::drag_to`） |
| 禁 hover | 所有交互只用 click / drag，不依赖鼠标悬停 |

### 5. 打包

```bash
cargo apk build --release            # 产出 target/release/apk/geolens-*.apk
# 或者：
cargo ndk -t arm64-v8a -o ./jniLibs build --release
```

### 6. 体积提示

内置字体（vivo Sans Medium + DemiBold）会让 APK 多出约 15MB。
第三阶段建议做**字表裁剪**：只保留 3500 常用字 + 几何符号 + 拉丁/希腊字母，
可压到 1.5MB 左右；桌面端保留全量字体即可。
