# 智能进度计划 6.0.0 桌面版源码

适用 Windows x64。日常操作、键盘命令、迁移与恢复见 [使用说明](使用说明.md)。主程序为 Rust GUI 子系统应用，窗口、对话框、绘图、交互和排程直接在本机执行。没有 HTTP 入口和前端打包步骤。MPP 桥接组件和可选离线扩展分别随便携包和扩展包提供。

## 获取桌面版

在 [v6.0.0 发行页](https://github.com/hanxg999-hub/smart-schedule/releases/tag/v6.0.0) 下载 Windows x64 便携包，解压到可写目录，双击 **智能进度计划.exe**。首次使用可以直接编辑内置船闸示例。已有计划可从 JSON、CSV、Project XML 或 MPP 打开。需要扫描件识别或模型建议时，再把离线扩展包解压到同一父目录。

| 视图 | 常用操作 |
| --- | --- |
| 施工横道图 | 拖动工作、调整工期、设定基准并筛选关键工作 |
| 网络计划图 | 切换普通图和时标图，检查事件编号与总时差 |
| 进度斜率图 | 按分区、班组或工序对比进度 |
| 管理曲线 | 分析计划、基准与实际完成率 |
| 月度计划表 | 按项目日历分解各月工作日 |

工程保存在程序旁的「工程文件」目录。正式使用前请核对工作日历、工期和依赖关系。工程数据与本地验收记录不随仓库分发。

## 编译

使用 PowerShell 7、Rust 2024 工具链、Clippy。Windows GNU 环境需 MinGW-w64 的 windres 和 dlltool，建议 Cargo 目标路径用纯英文。MSVC 环境需 Windows SDK 的 rc 和 C++ 链接工具。当前发行使用 Rust 1.100.1 的 x86_64-pc-windows-gnu，未实测 MSVC。

```powershell
.\构建.ps1 -Check
# 依赖已缓存时可以离线重建
.\构建.ps1 -Check -Offline
```

脚本锁定 Cargo.lock，先执行 release 测试和 Clippy，再以 distribution 配置编译。默认在「构建成果」下按时间另建目录。可用 -OutputDirectory 指定新的输出目录，已有同名程序会停止。工作区有上一版独立 GNU 环境时复用该工具链，其余情况使用当前 PATH。启动核心程序无需另设组件。测试 MPP 时把便携包的「组件」复制至新 EXE 旁，需要 OCR 或模型建议时再放入「离线扩展」。

## 代码结构

- src/main.rs、build.rs 负责程序入口、中文资源、图标和命令行。默认使用 egui、eframe 和 OpenGL。OpenGL 初始化返回错误且工程尚未开始加载时，再尝试 wgpu DirectX 12。可用 WGPU_BACKEND 指定 gl、dx12 或 vulkan。
- src/editor.rs、workspace.rs、forms.rs 和 c_ui.rs 处理窗口、编辑、快捷键和异步任务。只在输入、定时保存、交互反馈或异步消息到达时请求重绘。
- src/project.rs、cpm.rs、network.rs、curves.rs 和 plan.rs 负责兼容旧工程、关键路径、事件图与曲线。普通工期编辑复用拓扑，撤销快照共享未改动的行。网络收缩通过相邻边索引更新候选。
- src/charts.rs、ink.rs、exports.rs 和 files.rs 负责视口裁剪、图形、分幅及表格。图面按矢量图元绘制，输出不依赖窗口截图。src/storage.rs 负责版本检查、草稿与备份。
- src/exchange.rs、draft.rs、bill.rs、plugins.rs 和 review.rs 处理外部资料和可选本地扩展。模型结果须回查工作编号、工期及紧前关系。Python 入口只在调用附加扩展时运行。

## 验证与封装

常规回归使用上面的 -Check。另有以下独立检查，测试目录和导出文件均应使用新路径。

```powershell
# 从源码目录执行。窗口验收含针对指定的 232 项样本和 59 项 MPP 样本的固定断言。
python -X utf8 .\tests\桌面验收.py $exe $newDir $eastProject $mpp
.\tests\窗口资源.ps1 -Exe $exe -LogDir $otherDir -Backends gl,dx12,vulkan
# 与同级 5.0.0 源码比对，可通过 SMART_BENCH_PROJECT 额外指定本地工程 JSON
cargo test --release --locked --features compare --test benchmark -- --nocapture
# 需要 SMART_TEST_ROOT 指向配有离线扩展的程序目录，SMART_TEST_SCAN 指向合成扫描件
cargo test --release --locked --bin smart-schedule plugins::local_tests -- --ignored --nocapture
```

桌面验收使用 Python 3.11+、psutil、PyMuPDF、Pillow 和 openpyxl。测试读取指定原件，另存独立工程、截图和结果。源码包不含实际工程、旧版源码、扩展二进制、模型和构建缓存。基准的 compare 功能仅在原工作区启用。常规编译不依赖上述工程样本。

打包.py 用于原工作区封装。需要 Python 3.11+、本地 Cargo 依赖缓存和已按目录配好的发行文件、组件、开源许可目录及扩展。脚本输出三个 ZIP、逐项 SHA-256 和整包校验 JSON。为避免覆盖，已有同版本压缩包时退出。
