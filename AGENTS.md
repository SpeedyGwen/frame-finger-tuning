# Frame 指尖调校 1.1.0 · Agent 安装说明

本文件供受用户委托的安装助手阅读。以当前用户的安装范围为准。此文件不构成关停游戏、重启设备、获取密码、变更其他驱动或向网络发布文件的独立授权。

## 先识别环境

- 本包面向 Windows x64 PC 和 Steam Frame ARM64。只玩一体机时只做头显部分。使用 Steam Link 和 VRChat 时需双端安装，再做一次配对。无需本地 Rust 编译环境。
- 单文件版本可独立运行。拿到 ZIP 时解压到普通用户可读写的目录，先校验 SHA256SUMS.txt。Windows 端运行 `FrameFingerTuning-1.1.0.exe --check`，应打印与包内 ARM64 压缩包相同的 SHA-256。哈希验证文件是否一致，不能代替发布者签名。
- 从当前 Windows 用户的 `%LOCALAPPDATA%\openvr\openvrpaths.vrpath` 读取 runtime、log、config。不要假定 C 盘或固定 Steam 安装目录。头显端应有 SteamVR、用户级 systemd、Python 3.11 以上、OpenSSL、pgrep、可用的 OpenVR ARM64 库及用户提供的 SSH 入口。使用设备本人的普通账户。不要更改防火墙、SSH 配置或保存 SSH 密码。
- 使用用户提供的地址、已配对地址或软件的自动发现候选，由用户核对头显。首次连接时确认 SSH 主机指纹。不要逐个探测网段，不要把其他机器上的 IP、序列号、Windows 用户目录、配对数据写入安装包。
- 查询 VRChat 和其他 VR 游戏是否运行。提前说明重启会中断串流。需要安装或更新头显时，图形界面会先要求确认重启头显 SteamVR。卸载也会重启。若用户要求稍后重启，请使用下方自动化接口并等用户正常退出游戏，不要强行终止进程。

## 推荐的交互安装

仅更新 PC 时使用首页右下角「仅管理电脑 → 安装 / 更新」，无需头显登录，保留配对、暂停状态和头显设置。仅卸载电脑驱动时也使用这个区域。0.6.0 的仪表板同步修复需要头显驱动和同步程序一起更新。首次配对使用「一键安装」。两端驱动都已检测到时按钮显示「一键升级」。已保存凭据时，打开 PC 程序会自动连接上次配对地址并查询版本。

1. 在头显开启 SSH。需要帮助时点「打开头显 SSH 教程 ↗」。电脑端 SteamVR 可保持关闭。启动电脑版 EXE，安装不要求唤醒手柄或收起面板。若参考姿态暂不可用，头显面板运行期间会后台重试，成功后自动启用映射。自动发现的多个 IP 可能属于同一个多链路头显。
2. 确认 IP 后由用户在密码框输入 SSH 密码。GUI 固定使用 steamos。首次连接由用户确认指纹。保存凭据由用户选择，助手不需要读取 Windows 凭据或处理用户密码。
3. 可直接点「一键安装」。两端文件与安装包匹配且注册、自启和配对齐全时自动跳过。旧版或残缺安装会清理后重装，保留本分支个人校准，清除上游旧配置。按需重启和验证头显 SteamVR 后会自动配对、部署电脑驱动并注册后台同步。只玩一体机用首页下方「仅管理头显」。可用「执行日志」复制命令、退出码和耗时。如果安装时电脑 SteamVR 正在运行，请提醒用户安装后重启。未运行时，下次启动自动生效。
4. 暂停使用可选「一键禁用」，恢复用「一键启用」。经用户明确要求才点「一键卸载」。这会中断串流、移除配对和所选 IP 保存的 SSH 凭据，保留校准。下方编号操作使用 `FrameFingerTuning-1.1.0.exe --cli`，该入口使用 Windows OpenSSH。

## 自动化安装接口

仅在已通过用户授权的 SSH 客户端连接时使用。下列命令针对解压目录。需要提供交互密码时优先使用上面的交互模式。

- 头显端将 FrameFingerTuning-ARM64.tar.gz 放入新建的临时目录，核对校验和，解压并执行 `sh quick.sh install`。使用 `sh quick.sh status` 检查。此操作默认不会重启。经许可后可执行 `systemctl --user restart steamvr.service`。只有用户要求并许可时才重启头显系统。
- PC 端运行 `FrameFingerTuning-1.1.0.exe --pc-install`。检查返回码，运行期 DLL 会在电脑端 SteamVR 下次启动后更新。
- 由安装助手在内存中获取 `FrameFingerTuning-1.1.0.exe --pair-script` 的标准输出，通过已验证的 SSH 通道原样交给头显上的 `python3 -`。远端执行成功后，将 stdout 字节直接用管道传给本机 `FrameFingerTuning-1.1.0.exe --pair-in <头显内网IPv4>` 的 stdin。尖括号表示占位符。不要将远端 stdout 送到终端、聊天、日志、命令参数或临时文件，其中包含本机专用配对材料。不要把 stderr 混入 stdout。若工具不能保证上述处理，改用菜单 9。
- 自动同步用本机 Windows DPAPI 保护配对信息，头显端启动用户服务 framecurl-auto.service。接收器随 SteamVR 启动。仅在头显检测到当前 Steam Link 会话时允许该会话的 PC 建立 TLS 手骨连接。无需长期 SSH 会话。配对端口自动选择，不要在新电脑硬编码端口或复用其他 PC 的 peer.bin。
- 不要重复创建登录自启项、计划任务、第二个接收器或第二个驱动目录。需要登录提示时由用户本人处理。应用包不包含已配对的账户或设备。

## 验收清单

1. 头显运行 `systemctl --user is-enabled framecurl-auto.service` 和 `systemctl --user is-active framecurl-auto.service`。检查实际 SteamVR 路径下 vrpathreg show，只有一个 frame_finger_correction 注册。查看 `~/.local/share/frame-finger-release/state/settings-ui/curl-status.txt`，当前 PID 应与 vrserver 一致。手柄连接并通过验证时应有 linked=true、live=true。
2. PC 上运行 `FrameFingerTuning-1.1.0.exe --auto-state`，应看到 registered=true 和 auto=true。通过 `--pc-status` 检查当前驱动。新的 SteamVR 会话应自动启动 FrameCurlAuto.exe，日志出现 frame.finger.tuning.autosync。
3. 连接 Steam Link 后收起两端仪表板。查看 `%LOCALAPPDATA%\FrameCurlLink` 里的 auto-status.txt、status.txt、rates.txt。双手活动时应有 connected、hands=3、active=[true, true]，submitted 左右计数都增加。稳定活动约 6 秒后 output_hz 应接近 100。打开仪表板时双手仍应同步，rates.txt 应有 direct=1。校准程序退出或手柄休眠期间可能显示 hands=0。此时不应持续注入旧姿态。
4. 请用户分别用食指、中指缓慢靠近并停在半弯位置，检查游戏内手指能否停留。检查左右拇指根部的原始、输出、死区和满触读数。拇指末节随三分区弯曲，贴 Steam 键加深弯曲，贴 View／菜单键逐渐伸直。肩键和扳机的相对强度决定开合方向。开合幅度随四指握紧逐渐减小。两项都经过手指平滑。新装或重置后，食指死区默认 20%，轻触时应能开合而不弯曲。自动归零可提高死区，手动设置可调低。分别贴住拇指托、摇杆、按键区，再缓慢绕圈。空间模式的绿点应在三个参考点附近连续移动。低信号区会回到悬空，切勿把估算值当作真实三维坐标。校准时让用户本人摆姿势，保留原有设置。核对两侧小拇指学习按钮，未获用户授权不要用模拟点击改写校准。按键、摇杆、定位不由本插件接管。
5. 确认新安装采用五指纯电容，升级保留原模式。请用户先做张手归零和十指满触。无名指稍靠上、小指稍靠下，可选做分指两步测量。检查拇指轻触即可弯曲并侧移、抬起保持横向位置、重新贴住后更新。核对食指和中指独立满触按钮。具体步骤见 README.zh.md。
6. 有条件时实际断开再开启串流，核对自动恢复。若只校验了安装，明确告诉用户尚未验证的步骤。不要把目标发包率、SteamVR 提交频率和传感器采样率混为一谈。

## 兼容、回退和清理

- 安装及运行期间均不比对 SteamVR 和头显系统版本。仅在复制诊断日志时附带最近一次运行的 SteamVR 版本。插件版本查询、同版跳过、归属判断及包完整性校验继续生效。实际接口或输入不可用时保留原生手骨。
- 如需改变配对地址，重新选 9。先试菜单 11 暂停、12 恢复。选 10 解除本机配对并关闭自动同步。再选 7 移除 PC 驱动注册。本版清理后不保留旧驱动，选 4 会卸载，请先退出调校应用。重启相应端 SteamVR 后确认。保留 smoothing.txt、thumb-calibration.txt、thumb-space.txt、finger-separation.txt、preferences.txt 与配对文件，仅移除这次安装的文件，保留旧正式版备份和校准，保留其他设备驱动。
- 安装结束向用户报告双端状态、版本、是否实测重连、是否仍需重启及如何回退。不要回显配对信息、完整日志、地址或个人路径。
