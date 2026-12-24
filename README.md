# 智能进度计划 6.13.0 桌面版源码

适用 Windows x64。日常操作、键盘命令、迁移与恢复见 [使用说明](使用说明.md)。主程序为 Rust GUI 子系统应用，窗口、对话框、绘图、交互和排程直接在本机执行。没有 HTTP 入口和前端打包步骤。MPP 桥接组件和可选离线扩展分别随便携包和扩展包提供。

## 获取与更新

在 [发行页](https://github.com/hanxg999-hub/smart-schedule/releases) 按版本号获取已发布的 Windows x64 便携版，解压到可写目录后打开 **智能进度计划.exe**。自 6.3.0 起支持在「设置 → 软件更新」中升级。旧版可以继续独立使用。先用 JSON 交换工程并保留原件。可选 OCR 和模型功能沿用 [6.0 离线扩展](https://github.com/hanxg999-hub/smart-schedule/releases/download/v6.0.0/SmartSchedule-v6.0.0-offline.zip)，将其中的「离线扩展」放在新版 EXE 旁即可。

| 视图 | 常用操作 |
| --- | --- |
| 施工横道图 | 拖动工作或右端，按选中工作检查前后关系，设定基准并筛选关键工作 |
| 网络计划图 | 在时标图上拖动调整，切换普通图检查事件、紧前紧后及时差 |
| 进度斜率图 | 自动选主要工序或手选增减，双击工序编辑，按分区、班组同图比较 |
| 管理曲线 | 分析计划、基准与实际完成率 |
| 月度计划表 | 按项目日历分解各月工作日 |
| 资源计划 | 按工作面查看人员、机械、班组投入，追踪批次进退场和转场 |

横道图「全部分区」下点击工作名称前的箭头，可分别展开区域、单体和具体工作。用「分级」统一展开、展开至单体或全部折叠。编辑工作可调整区域和单体。Excel「分级进度计划」提供可折叠的行大纲。汇总行不重复计入工程量和资源。

右上角「设置」包含界面与常规、打印输出、软件更新。工程库、软件设置及实际工程资料不随仓库分发。更新功能仅访问公开的正式发布，无需用户令牌。自动检查默认关闭，安装需明确确认。

6.13.0 使用本机绘制的柔光底图、半透明悬浮工具栏、分段视图和圆角面板。各类对话框使用高对比度底色。可以在「界面与常规」启用「降低透明度」。不采集屏幕，PDF、SVG、PNG 等工程图表输出继续使用原有版式。

右上角铃铛直达软件更新。首次使用可在底部选择是否订阅。开启后启动时检查，长期开启的客户端每 24 小时检查一次。可分别关闭两项或隐藏提醒卡片。仅在签名校验通过且实际版本较新时提示。提醒状态按版本记忆，支持推迟一天、跳过或恢复。验收模式使用独立样例，无法下载或安装。

按 K 展开各视图共用的工作清单。选择紧前工作后点「连至…」，指定关系和时距，再单击紧后工作。支持按开工时间或施工分区整理行序，Ctrl + Z 撤销。Ctrl + 滚轮缩放，Ctrl + 0 适应窗口。

## AI 一键排布

「AI 一键排布」支持班组、人员与机械的项目合计上限和同名资源上限。自动优化先检查工期、节点、移交和资源限额，再在可用时差内错峰，尝试压低峰值并减少闲置。工程 JSON 保留限额，Excel 可复查每日占用。未登记的资源不会计入峰值，实际投入和作业面条件须另行核定。

6.13.0 的横道图和网络图支持「全部分区」、单区与「全部明细」。网络图沿用全工程事件和跨区接口。AI 一键排布默认开启「缺工效自动估算」，按区域、单体和工序归并，保留施组和手填数据。用工序、单位和工程量匹配可编辑的组日产量，在工期、移交和共享设备约束下建议人机投入。施组资源配置和工效经本机解析、核对单位后换算工作日。资源调平按同类同名总量检查并行占用，保留节点、移交和手改工期。使用说明中列有模板、适用条件和复核方法。

支持按施工区域整合分项及工序、工作面交接、分段流水与专业交叉、同班组冲突校核及目标工期优化。试排页可复核交出范围、接收范围和可用日期。工作面里程碑与工程一起保存。Excel 可另列报审与开工准备日期。

导入工程量清单后进入清单复核。先区分计量项、计划项、章节、费用、汇总和待核项，再按分部、分项、工序或逐条生成工作。支持改名归并、保留单项、筛选勾选和来源追踪。不同工序或不同单位的数量分列，Excel 增加「清单归并」和有节点要求时的「节点复核」。

有工期目标时默认试配缺项。保留原文工期、产能和手填关系。按施工部位、作业内容推定工作面接口，受项目日历、已关联节点及截止日期约束。本机模型可对常见施工类别给出相对耗时建议，未配置模型时可使用本机规则。

按 Ctrl + I 选择「导入工程资料」，按分类拖入或选择工程量清单、招标文件和施工组织设计。支持 XLSX、XLSM、XLS、CSV、TSV、DOCX、PDF、TXT 和 MD。可选填项目起止参数和补充要求，按主要工序数量筛查草案。无需准备资料即可点击「查看三份资料示例」体验。

- 从 6.4.1 起，单份清单、合并试排和手动新增均不设固定条数上限，Excel 导出按工作表实际行数容量检查。文件大小、PDF 页数和日历范围仍按使用说明执行。
- 本机读取清单工程量、起止日期、目标日历天数、工期、产能、施工段和紧前关系。原文有冲突时保留出处并提示。可选本机 Qwen 对关键段落补提工序名称，候选须能在原文定位。模型不填工程量、工效和日期。
- 支持分区平行、分段流水、交叉搭接和顺序施工。草案可增减工作、编辑工期和关系、查看来源。缺少工期依据时标为暂列，可选「自动优化工期」。复核后另建工程，五个进度视图与资源计划共用同一份排程。需结合施工条件核定资源、技术间歇和合同节点。
- 「快速生成」可按日历天或工作日设目标。支持粘贴工序、工作日、紧前、施工段四列，也可用本机模型分解文字描述。表内显示关键工作和横道预览，重排保留固定工期和手填关系。无离线扩展时仍可按清单和规则试排。

## 维护发布

Windows 主程序从 6.3.0 开始使用签名升级包。修改 Cargo、Windows 资源及界面版本并完成验收后，用 v主版本.次版本.补丁号 标记正式版。发布 Windows x64 完整便携包 SmartSchedule-v版本号-windows-x64.zip 和 SHA256SUMS.txt。另将以下脚本生成的 SmartSchedule-update.json、SmartSchedule-v版本号-update.zip 放在同一个 GitHub 正式版本中。更新包仅替换程序，不更新组件和离线扩展。

~~~powershell
.\生成更新包.ps1 -Exe $releaseExe -OutputDirectory $newRelease
cargo test --release --locked --bin smart-schedule update::tests::public_release -- --ignored --nocapture
~~~

脚本在发布专用 Windows 账户使用已有 CNG 密钥，仓库仅存对应公钥 src/release_key.txt。签名覆盖产品、架构、版本、字节数和 SHA-256。独立分支维护者必须自备密钥、更换公钥并把 src/update.rs 内 REPO 改为自己的仓库。私钥不随源码分发，丢失签名能力时需通过可信渠道另发完整便携包。正式包未附 Windows Authenticode 证书。

6.13.0 默认「国内优先」。依次尝试 gh-proxy.com、自设 HTTPS 备用目录（如有）、gh-proxy.org、github.boringhex.top、ghproxy.net 和 GitHub。第三方线路用于读取同一组公开发行附件。签名、大小、整包 SHA-256 和解包检查全部通过后才备份并替换主程序。旧配置中的自动切换迁移为国内优先，保留仅 GitHub、共享目录以及用户在本版明确选择的 GitHub 优先。不会因此开启自动联网。

每条线路连接上限 6 秒，清单 10 秒，升级包每次尝试 90 秒，连续低于 4 KiB/s 达 15 秒会换线。下载中断时，已收到的有效范围按版本和签名摘要保存，下一线路或下次确认时续传。整轮没有进度则退出，最多尝试三轮。共享目录直接读取完整文件。发布流程仍生成四个附件。如有独立的国内 HTTPS 存储，先放版本包，最后同步签名清单，确保支持 GET、Range 及 206 响应。客户端不接受清单指示的第三方下载地址。

显式联网回归使用 SMART_TEST_CHANNEL=mirror、alternate、independent、secondary 或 official。离线验签用 folder 并设置 SMART_TEST_SHARE。可设 SMART_TEST_EXE 逐字节核对正式 EXE。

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
