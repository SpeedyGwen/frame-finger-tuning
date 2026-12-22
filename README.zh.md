# Frame 指尖调校

[English](README.md) · **简体中文** · [日本語](README.jp.md)

[下载 Windows x64 单文件版 v1.1.0](https://github.com/WhitefoxQAQ/frame-finger-tuning/releases/download/v1.1.0/FrameFingerTuning-1.1.0.exe) · [版本记录](https://github.com/WhitefoxQAQ/frame-finger-tuning/releases) · [验证构建来源](#验证-github-actions-构建来源)

[![Public build](https://github.com/WhitefoxQAQ/frame-finger-tuning/actions/workflows/build.yml/badge.svg?branch=main)](https://github.com/WhitefoxQAQ/frame-finger-tuning/actions/workflows/build.yml?query=branch%3Amain)

通过 Steam Frame 原装手柄的电容信号控制十指连续弯曲。你可以在头显里校准，用于一体机游戏，也可以通过 Steam Link 将手骨同步到支持骨骼输入的 PCVR 游戏。

Forked from [wassan0330/frame-finger-correction](https://github.com/wassan0330/frame-finger-correction)。本版基于 [SgZincanya/frame-finger-tuning 的 52939fd](https://github.com/SgZincanya/frame-finger-tuning/tree/52939fdc35733182d1205a64240cadfd9cc5b42d) 继续开发。社区独立维护，与 Valve 无隶属关系。Windows 程序未签名。

## 1.1.0 更新

运行 **FrameFingerTuning-1.1.0.exe** 升级两端。需要更新头显时，程序会先询问是否安装并重启头显 SteamVR，取消即可停止。若安装时 PC SteamVR 正在运行，请在完成后重启一次。

**手指开合**　滑块右侧的范围按钮依次切换「全指」「四指」「仅食指」。全指包含拇指，四指让拇指独立。最右侧的「食指死区」可以单独开启。肩键和扳机决定方向，握得越紧，开合幅度越小。半握时保留约 91%，握紧时约 13%。设置按手柄的映射状态生效。

![握拳时的开合曲线](docs/grip-response-zh.png)

**后台运行**　点「退出应用」，在 5 秒内选择「后台运行」。也可点仪表板关闭按钮。面板和图标会隐藏，手骨继续同步。从应用列表再次打开可唤回。选择「退出应用」并确认才停止映射。

**同步与诊断**　首页的左右手 Hz 分别统计电脑端成功提交给 SteamVR 的次数。缺少统计时显示横线。网络分段到达时会先拼成完整手骨帧，短暂中断最多保留 150 毫秒，明确断开后停止。进入「执行日志 → 重新检查插件」查看注册、加载与实际回调信息。没有头显凭据时只检查电脑。

四指现在逐指自动选择输入。优先使用电容，缺少样本时临时采用 SteamVR 原生手骨的弯曲量。蓝条和校准只使用真实电容样本，0% 和静止值都有效。拇指仍按原有三分区和末节设置工作。可在电脑端「查询版本 → 执行日志」查看各手的输入来源和插件提示。

「手指开合」右侧的「食指死区」默认关闭。扳机悬空仍有底值时，开启补偿并设置该手的食指死区，再打开此按钮。两个触点先各自扣除死区，再计算开合。详见[输入排查指南](docs/steam-frame-input-101.zh.md)。

打开 PC 窗口会检查 GitHub 的最新正式版，只提示下载。

![1.1.0 · Finger spread](docs/spread-controls.png)

## 1.0.0 更新

**拇指末节** 默认跟随拇指托、摇杆和按键区校准后的弯曲量。轻贴 Steam 键会加深弯曲，移向左手 View 键或右手菜单键会逐渐伸直。接触越强，作用越明显。

**食指弯曲** 使用扳机和肩键原始电容中的较大值，再应用食指校准。默认死区为 20%，轻触时可以先控制开合。自动归零取 20% 和实测死区中的较大值。精细调节可手动调低。混合模式的机械按压只影响弯曲。

**手指开合** 使用肩键与扳机表面的原始电容占比。肩键占优张开，扳机占优收拢。两者相等或同时为零时回到自然位置。当前版本的死区选项和握拳衰减见上文。开合滑块控制幅度，初始为 50%，0% 关闭。只联动开启映射的手指。

**手指平滑** 调节各指弯曲、拇指末节、空间移动和开合的响应速度。0% 直出，调高会抑制抖动并增加延迟。蓝条和校准用的原始读数不经过滤波。

打开 PC 程序时会填入上次配对的头显地址。如果已保存该地址的 SSH 凭据，程序会自动核对指纹并查询版本。头显离线时最多重试两次。更换 IP 后请重新选择地址。自动连接不会安装或重启驱动。

## 0.6.0 更新

请用 **一键升级** 同时更新头显、电脑驱动和同步程序。若电脑 SteamVR 正在运行，更新后请重启。原有校准会保留。

打开 SteamVR 仪表板时，[头显驱动](src/curl/relay.rs) 会继续向已配对的同步程序提供实时手骨。电脑按采样时间插值，减少串流抖动。发送频率约每 250 毫秒刷新一次，0 Hz 表示当前没有有效手骨帧，横线表示暂无统计。

OpenVR 返回 InvalidHandle 时，安装程序会尝试从头显自带的 SteamVR 文件恢复参考姿态。

底部的 **手指平滑** 同时控制双手所有映射手指的平滑与防抖。0% 直出，建议从 40% 开始。快速松开后若仍有回弹，可向右调高。如果回握跟手性不足，向左调低。蓝条与校准样本保持原始输入。

安装时手柄可以休眠，仪表板也可以保持打开。

安装程序优先复用有效的手骨参考姿态。如果 OpenVR 暂时无法提供左右手的张开和握拳姿态，安装和配对会继续。保持头显调校应用运行即可后台重试。等待期间使用原生手骨，驱动读到完整姿态后自动按原有设置映射，无需重装。

若一直显示等待，请在电脑点 **查询版本**，再复制 **执行日志**。最近一次重试会显示 OpenVR 接口、出错的手和姿态、错误码与耗时。

## 手指平滑

打开头显里的 **快速校准** 或 **精细调节**，在底部点击或拖动「手指平滑」。松开即保存，双手共用。

- **0%** 直接使用校准、分指修正后的输入，关闭手指平滑。要看未经校准的传感器读数，请看蓝条。
- **40%** 为默认值。手指静止时抑制抖动，快速动作时加快跟随。
- **100%** 平滑最强，响应也最慢。觉得动作跟手性不足时向左调。

平滑作用于开启映射的手指和拇指空间位置。校准采样、原生输入和 PC 同步的 100 Hz 插值保持不变。算法参考 [Roy Controller Finger Smoother](https://github.com/ShigemoriYuuya/roy-controller-finger-smoother/tree/6a57896f0f09611c76be835c1b159e6c5fd28917) 的 One Euro 思路，在头显端对每指目标量独立滤波，再计算手骨。

## 第一次使用

1. PCVR 用户先安装 Windows x64 版 SteamVR。全新环境请完成一次初始化，让 SteamVR 生成运行时与配置路径，随后可以关闭。
2. 电脑和头显连接同一可信局域网。按 [Valve 官方教程](https://partner.steamgames.com/doc/steamhardware/steamframe/setup) 打开头显 SSH，设置 `steamos` 密码。
3. 打开下载的 EXE，自动发现或手动填写头显内网 IPv4。多链路可能显示同一台头显的多个地址，选一个可用地址即可。第一次连接请核对主机指纹。
4. 输入密码，点 **一键安装**。两端都检测到已安装时，按钮显示 **一键升级**。程序会检查已安装的插件和配对，按需更新头显、重启头显 SteamVR、安装电脑驱动并配对。重启会中断串流。只玩一体机可选首页下方的「仅管理头显」。
5. 在头显打开 Steam Link。收起两端面板，电脑显示「双手同步中」即可进入游戏。电脑窗口可关闭，头显调校应用请保持运行。

![电脑调校中心，图中为示例地址](docs/desktop-zh.png)

**凭据和隐私**　自动发现使用本地名称解析、Steam 广播历史和上次配对地址。候选地址需要本人核对。「保存凭据」默认关闭，开启后通过 Windows 凭据管理器按地址保存并核对主机指纹。点「忘记凭据」删除。自动同步使用独立的配对信息，由 Windows DPAPI 保护。

## 头显校准

快速校准和精细调节页均可点击「退出应用」，在五秒内选择「后台运行」，或直接点击仪表板底栏的关闭按钮，隐藏面板和图标并保持映射。再次启动应用可唤回面板。确认「退出应用」会停止映射。

| 步骤 | 操作 |
| --- | --- |
| 张手归零 | 松开扳机，抬起拇指，放松张手。准备 3 秒，保持 1.5 秒。在同一快速校准页重试时，只补测未通过的手指。 |
| 握紧校准 | 拇指贴常用位置，食指贴扳机，中指贴握把。无名指稍靠上，小指稍靠下。准备 2 秒，自然握住 1.5 秒。 |
| 分指校准 | 无名指和小指的初始死区为 25%。在精细调节中改为 10%，就按 10% 生效。可随时重新应用 25% 预设。如果两指仍然跟动，分别单弯两指进行实测修正。 |
| 精细调节 | 蓝条是原始值，灰线是基础死区，黄线是当前生效死区，红线是满触，绿条是输出。点蓝条调整基础死区，点「满触」可单独重测一指。 |

![头显精细调节，读数为演示](docs/headset-zh.png)

试着让食指、中指停留在半弯，再让拇指依次轻触拇指托、摇杆和按键区。拇指悬空会伸直，左右位置保留到下一次有效接触。三个 0 mm 对应虚拟基准 −16、−2、+25 mm。电容只能估计接触区，无法追踪空中的真实三维位置。

## 技术实现

- **采样与归零**　头显端的 [C++ 校准模块](src/correction/frame-finger-bank.hpp) 验证手柄身份并管理每指校准范围。归零期间即使电容值不再变化，也可通过同手持续更新的骨骼帧确认静止读数。
- **手骨生成**　[Rust 输入通道](src/curl/channels.rs) 将原始值减去零点，再除以有效行程并限制在 0–1。[分指算法](src/curl/separation.rs) 按方向扣除较弱通道中的串扰。[拇指算法](src/curl/thumb.rs) 融合三路信号，绕拇指根部局部 Y 轴进行侧展，再通过 [参考姿态插值](src/curl/poses.rs) 生成手骨。
- **串流**　[头显同步服务](scripts/auto-host.py) 在匹配的 Steam Link 会话中向配对电脑提供 TLS 手骨流。[接收器](scripts/interpolate.rs) 用 18 ms 缓冲进行 100 Hz 目标插值，间隔超过 75 ms 时不跨段插值，网络静默最多保留 150 ms，明确断开立即清除。输出频率与硬件采样率、游戏帧率不同。
- **注册**　运行时通过 [OpenVR Applications](scripts/autostart.rs) 注册同步程序。关闭时通过 [配置模块](scripts/pc_config.rs) 更新清单列表及本应用自启项。驱动由 SteamVR 的 `vrpathreg` 注册。

## 兼容性与恢复

程序直接使用可用的 OpenVR 接口并检查手柄实时输入，不比对 SteamVR 或头显系统版本。复制执行日志时会附上最近一次运行的 SteamVR 版本号，供排查使用。内部接口变化可能影响追踪。仅通过按键判断手势的游戏或部分模型可能显示不同的手势。

- 没有数据时请唤醒手柄、收起面板、确认同步已启用。反馈问题可复制「执行日志」摘要，说明版本、模式和复现步骤。不要上传原始日志、密码或配对文件。
- 「一键禁用」保留配对和校准，「一键启用」恢复使用。「一键卸载」移除双端驱动注册、本机配对及所选地址凭据，仅保留本项目的头显校准。头显 SteamVR 会重启，电脑 SteamVR 如在运行也需重启。卸载头显驱动会影响连接该设备的其他电脑。

## 验证 GitHub Actions 构建来源

打开 `main` 分支上成功的[公开构建](https://github.com/WhitefoxQAQ/frame-finger-tuning/actions/workflows/build.yml?query=branch%3Amain)，登录 GitHub，在 **Artifacts** 下下载 **FrameFingerTuning-Windows-x64** 并解压。[构建流程](.github/workflows/build.yml)在 Linux ARM64 上编译头显组件，传到 Windows 后校验摘要，再构建和测试单文件安装包。PR 构建不生成来源证明。

在解压目录运行以下命令，将 EXE 的 SHA-256 与构建摘要及压缩包内的校验文件比对。第二条命令需安装并登录 [GitHub CLI](https://cli.github.com/)。请核对验证结果中的源码提交与构建页面一致。其他版本请替换文件名。

```powershell
Get-FileHash .\FrameFingerTuning-1.1.0.exe -Algorithm SHA256
gh attestation verify .\FrameFingerTuning-1.1.0.exe --repo WhitefoxQAQ/frame-finger-tuning --signer-workflow WhitefoxQAQ/frame-finger-tuning/.github/workflows/build.yml --source-ref refs/heads/main --deny-self-hosted-runners
```

**build-provenance** 包含 EXE 和 ARM64 压缩包的签名证明，可与文件一起保存，便于日后验证。

原 v1.1.0 Release 安装包在引入此流程之前发布，请使用该版本随附的校验值。[来源证明](https://github.com/WhitefoxQAQ/frame-finger-tuning/attestations)可核对源码和工作流，不能代替 Windows 代码签名，也不保证 Defender 的检测结果。

## 构建和测试

在 Linux ARM64 环境准备 Rust、C++17、Python 3.11+、OpenSSL、Cairo、EGL、OpenGL、pkg-config、binutils 和 SteamVR SDK。根据需要设置 `STEAMVR_ROOT`、`OPENVR_HEADERS`，执行 `sh scripts/build-headset.sh`。将生成的 ARM64 压缩包复制到 Windows 源码根目录。

Windows x64 需要 Rust MSVC、Visual Studio C++ 构建工具和 Windows SDK。运行以下命令，输出位于 `build/windows/`。

```powershell
cargo fetch --locked
.\scripts\build-windows.ps1 -HeadsetPackage .\FrameFingerTuning-ARM64.tar.gz
```

[MIT 许可](LICENSE) · [项目来源](NOTICE.md) · [OpenVR 许可](third_party/openvr-driver/LICENSE) · [第三方声明](scripts/THIRD-PARTY-NOTICES.txt)

感谢 [TheValkyrja](https://github.com/TheValkyrja) 提供的[后台运行与唤回](https://github.com/WhitefoxQAQ/frame-finger-tuning/pull/5)、[开合范围](https://github.com/WhitefoxQAQ/frame-finger-tuning/pull/9)和[重启确认](https://github.com/WhitefoxQAQ/frame-finger-tuning/pull/6)方案。
