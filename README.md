# 智能进度计划 6.4.0 桌面版源码

适用 Windows x64。日常操作、键盘命令、迁移与恢复见 [使用说明](使用说明.md)。主程序为 Rust GUI 子系统应用，窗口、对话框、绘图、交互和排程直接在本机执行。没有 HTTP 入口和前端打包步骤。MPP 桥接组件和可选离线扩展分别随便携包和扩展包提供。

## 获取与更新

在 [6.4.0 发行页](https://github.com/hanxg999-hub/smart-schedule/releases/tag/v6.4.0) 获取 Windows x64 便携版，解压到可写目录后打开 **智能进度计划.exe**。已有 6.3.0 的用户也可以在「设置 → 软件更新」中升级。旧版可以继续独立使用。先用 JSON 交换工程并保留原件。可选 OCR 和模型功能沿用 [6.0 离线扩展](https://github.com/hanxg999-hub/smart-schedule/releases/download/v6.0.0/SmartSchedule-v6.0.0-offline.zip)，将其中的「离线扩展」放在新版 EXE 旁即可。

| 视图 | 常用操作 |
| --- | --- |
| 施工横道图 | 拖动工作、调整工期、设定基准并筛选关键工作 |
| 网络计划图 | 切换普通图和时标图，检查事件编号与总时差 |
| 进度斜率图 | 自动生成主要工序，按数量或手动勾选增减，按分区、班组同图比较 |
| 管理曲线 | 分析计划、基准与实际完成率 |
| 月度计划表 | 按项目日历分解各月工作日 |

右上角「设置」包含界面与常规、打印输出、软件更新。工程库、软件设置及实际工程资料不随仓库分发。更新功能仅访问公开的正式发布，无需用户令牌。启动检查默认关闭，安装需明确确认。

## AI 生成进度计划

选择「AI 生成计划 → 导入工程资料」，可分批选取工程量清单、招标文件和施工组织设计。支持 XLSX、XLSM、XLS、CSV、TSV、DOCX、PDF、TXT 和 MD。无需准备资料即可点击「查看三份资料示例」体验。

- 本机读取清单工程量、起止日期、目标日历天数、工期、产能、施工段和紧前关系。原文有冲突时保留出处并提示。可选本机 Qwen 对关键段落补提工序名称，候选须能在原文定位。模型不填工程量、工效和日期。
- 支持分区平行、分段流水、交叉搭接和顺序施工。草案可增减工作、编辑工期和关系、查看来源。缺少工期依据时标为暂列，可选「按目标暂排」。复核后另建工程，五个视图共用同一份排程。需结合施工条件核定资源、技术间歇和合同节点。
- 「快速生成」保留文字描述分解 3 至 20 项工序以及按行试排。没有离线扩展时仍可使用资料规则识别和按行试排。

## 维护发布

Windows 主程序从 6.3.0 开始使用签名升级包。修改 Cargo、Windows 资源及界面版本并完成验收后，用 v主版本.次版本.补丁号 标记正式版。发布 Windows x64 完整便携包 SmartSchedule-v版本号-windows-x64.zip 和 SHA256SUMS.txt。另将以下脚本生成的 SmartSchedule-update.json、SmartSchedule-v版本号-update.zip 放在同一个 GitHub 正式版本中。更新包仅替换程序，不更新组件和离线扩展。

~~~powershell
.\生成更新包.ps1 -Exe $releaseExe -OutputDirectory $newRelease
cargo test --release --locked --bin smart-schedule update::tests::public_release -- --ignored --nocapture
~~~

脚本在发布专用 Windows 账户使用已有 CNG 密钥，仓库仅存对应公钥 src/release_key.txt。签名覆盖产品、架构、版本、字节数和 SHA-256。独立分支维护者必须自备密钥、更换公钥并把 src/update.rs 内 REPO 改为自己的仓库。私钥不随源码分发，丢失签名能力时需通过可信渠道另发完整便携包。正式包未附 Windows Authenticode 证书。

更新默认从官方 GitHub Releases 读取签名清单与主程序升级包，失败时通过 gh-proxy.com、ghproxy.net 请求同一公开附件。国内优先会先走这两条备用线路，也可仅用 GitHub 或选择内网共享目录。各线路都验证签名、长度和 SHA-256。运行测试可设置 SMART_TEST_CHANNEL 为 mirror、secondary 或 folder，选择 folder 时另设 SMART_TEST_SHARE 为发布目录。设置 SMART_TEST_EXE 为正式 EXE 的路径可复核下载程序逐字节摘要。

## 编译

使用 PowerShell 7、Rust 2024 工具链、Clippy。Windows GNU 环境需 MinGW-w64 的 windres 和 dlltool，建议 Cargo 目标路径用纯英文。MSVC 环境需 Windows SDK 的 rc 和 C++ 链接工具。当前发行使用 Rust 1.100.1 的 x86_64-pc-windows-gnu，未实测 MSVC。

```powershell
.\构建.ps1 -Check
# 依赖已缓存时可以离线重建
.\构建.ps1 -Check -Offline
```

脚本锁定 Cargo.lock，先执行 release 测试和 Clippy，再以 distribution 配置编译。默认在「构建成果」下按时间另建目录。可用 -OutputDirectory 指定新的输出目录，已有同名程序会停止。工作区有上一版独立 GNU 环境时复用该工具链，其余情况使用当前 PATH。启动核心程序无需另设组件。测试 MPP 时把便携包的「组件」复制至新 EXE 旁，需要 OCR 或模型建议时再放入「离线扩展」。

## 代码结构

- src/materials.rs 负责原文匹配、工期与关系推算，material_ui.rs 负责资料选择和试排编辑，material_tests.rs 覆盖合成文件及冲突场景。src/ai.rs 和 src/离线扩展入口.py 负责本机工序分解、试排与审阅。src/picker.rs、preferences.rs 和 update.rs 负责工序选择、软件设置和签名更新。

- src/main.rs、build.rs 负责程序入口、中文资源、图标和命令行。默认使用 egui、eframe 和 OpenGL。OpenGL 初始化返回错误且工程尚未开始加载时，再尝试 wgpu DirectX 12。可用 WGPU_BACKEND 指定 gl、dx12 或 vulkan。
- src/editor.rs、workspace.rs、forms.rs 和 c_ui.rs 处理窗口、编辑、快捷键和异步任务。只在输入、定时保存、交互反馈或异步消息到达时请求重绘。
- src/project.rs、cpm.rs、network.rs、curves.rs 和 plan.rs 负责兼容旧工程、关键路径、事件图与曲线。普通工期编辑复用拓扑，撤销快照共享未改动的行。网络收缩通过相邻边索引更新候选。
- src/charts.rs、ink.rs、exports.rs 和 files.rs 负责视口裁剪、图形、分幅及表格。图面按矢量图元绘制，输出不依赖窗口截图。src/storage.rs 负责版本检查、草稿与备份。
- src/exchange.rs、draft.rs、bill.rs、plugins.rs 和 review.rs 处理外部资料和可选本地扩展。模型结果须回查工作编号、工期及紧前关系。Python 入口只在调用附加扩展时运行。

## 验证与封装

进度斜率图在 `desktopView.slopeCount` 保存 `"auto"`、`"all"` 或手动输入的正整数。旧工程的单组选择不再生效。界面和图纸共用同一份筛选结果，用户勾选项由 desktopView.slopePicked 按工作 ID 保存。纸面默认每幅 20 条，支持在设置中调整。工作日、排程关系、管理曲线和 Excel 全计划累计值不受工序数量影响。

自动数量计算在 `src/charts.rs`，主要工序筛选在 `src/curves.rs`。常规测试包括分区和班组超过 8 组、关键工作和同名工作、数字键入与保存、重排和撤销、分幅图例完整性。窗口验收的 `window.json` 在斜率图条目中记录有效工作数、模式和曲线条数。

常规回归使用上面的 -Check。另有以下独立检查，测试目录和导出文件均应使用新路径。

```powershell
# 从源码目录执行。窗口验收含针对指定的 232 项样本和 59 项 MPP 样本的固定断言。
python -X utf8 .\tests\桌面验收.py $exe $newDir $eastProject $mpp
# 独立合成样本的斜率图窗口和导出复核
python -X utf8 .\tests\斜率图验收.py $exe $newSlopeDir
.\tests\窗口资源.ps1 -Exe $exe -LogDir $otherDir -Backends gl,dx12,vulkan
# 与同级 5.0.0 源码比对，另可通过 SMART_BENCH_PROJECT 指定本地样本 JSON
cargo test --release --locked --features compare --test benchmark -- --nocapture
# 需要 SMART_TEST_ROOT 指向配有离线扩展的程序目录，SMART_TEST_SCAN 指向合成扫描件
cargo test --release --locked --bin smart-schedule plugins::local_tests -- --ignored --nocapture
cargo test --release --locked --bin smart-schedule ai::tests::offline_ai_plan -- --ignored --nocapture
cargo test --release --locked --bin smart-schedule material_tests -- --include-ignored --test-threads=1 --nocapture
```

桌面验收使用 Python 3.11+、psutil、PyMuPDF、Pillow 和 openpyxl。测试读取指定原件，另存独立工程、截图和结果。源码包不含实际工程、旧版源码、扩展二进制、模型和构建缓存。基准的 compare 功能仅在原工作区启用。常规编译不依赖上述工程样本。

打包.py 用于原工作区封装。需要 Python 3.11+、本地 Cargo 依赖缓存和已按目录配好的发行文件、组件、开源许可目录及扩展。脚本输出三个 ZIP、逐项 SHA-256 和整包校验 JSON。为避免覆盖，已有同版本压缩包时退出。
