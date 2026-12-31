// The page's words in Simplified Chinese, translated from the English (en.ts) and
// not converted from the Traditional: each keeps its own vocabulary (网关, 配置,
// 会话, 文件). Typed against the English keys, so a missing one fails the build.

import type { Messages } from "./index.ts";

export const zhCN: Messages = {
  // preflight.ts: the page refusing to start without a secure context.
  "boot.insecure.heading": "此网关需要安全连接",
  "boot.insecure.why": "远程桌面的视频、音频、剪贴板和键盘都需要安全上下文。",
  "boot.insecure.ways":
    "请通过 HTTPS、通过到 localhost 的 SSH 隧道，或在 http://localhost 访问。",

  // mediaLabel.ts: the Info card's Audio, Camera, Microphone and Video rows.
  "audio.noDecoder":
    "此浏览器没有 WebCodecs AudioDecoder，无法播放远程的声音。",
  "audio.block.decoder": "不支持音频",
  "audio.block.aacEld": "不支持 AAC-ELD",
  "audio.block.aacEldReason": "此浏览器无法解码 Mac 的 AAC-ELD 声音。",
  "media.khz": "{rate} kHz",
  "media.mono": "单声道",
  "media.stereo": "立体声",
  "media.channels": "{count} 声道",
  "media.audioStream": "{codec} · {rate} {channels} · {whose}",
  "media.passthrough": "由远程直通",
  "media.encodedByGateway": "由网关编码",
  "info.audio.unsupported": "此浏览器不支持",
  "info.audio.aacEldUnsupported": "AAC-ELD，此浏览器不支持",
  "info.audio.none": "此会话没有声音",
  "info.audio.stopped": "已停止：{error}",
  "info.audio.muted": "已静音",
  "info.audio.waiting": "正在等待音频格式",
  "info.device.notOffered": "此会话未提供",
  "info.device.notPlugged": "未接入：{error}",
  "info.device.plugging": "正在接入",
  "info.device.pluggedBut": "已接入，但{error}",
  "info.device.pluggedIdle": "已接入；{idle}",
  "info.camera.inUse": "远程正在使用",
  "info.camera.idle": "远程有程序使用摄像头时，才会打开此浏览器的摄像头",
  "info.mic.inUse": "远程正在录音",
  "info.mic.idle": "远程有程序录音时，才会打开此浏览器的麦克风",
  "info.waitingForTarget": "正在等待目标",
  "info.hostPicture.nothing": "尚未绘制任何内容",
  "info.hostPicture.lossless": "无损（{codecs}）",
  "info.hostPicture.h264Chroma": "H.264 为 {chroma}",
  "info.hostPicture.lossy": "有损（{codecs}）：主机的图像质量策略不是 Lossless",
  "info.video.standard": "未使用：Mac 的 Adaptive 画面由此页面解码",
  "info.video.oversize": "未使用：桌面超出了其视频流能承载的尺寸",
  "info.video.waiting": "正在等待视频格式",
  "info.video.composed": "未使用：主机的图形管道由此浏览器合成",
  "info.video.regions":
    "图块：桌面运动处为 H.264 区域（{regions}），静止处为静态图块 · 由远程直通 · 由浏览器原生解码器解码",
  "info.video.tiles": "未使用：图块是由此页面解码的图像",
  "info.video.stream": "{decode} · 由远程直通 · {decoder}",
  "info.video.streamStrips": "{decode} · 由远程直通，分 {count} 条 · {decoder}",
  "info.video.softwareDecoder": "由此页面的 WebAssembly 解码器解码",
  "info.video.nativeDecoder": "由浏览器原生解码器解码",
  "info.video.nativeDecoderHalved":
    "由浏览器原生解码器解码，其 4:4:4 色彩只以 4:2:0 显示",

  // connectionLabel.ts: the Info card's Connection row.
  "connection.ard": "Apple 屏幕共享，标准模式",
  "connection.ardHighPerformance": "Apple 屏幕共享，高性能模式",

  // Login.tsx and PinLogin.tsx: the logins.
  "login.checking": "正在检查身份验证…",
  "login.username": "用户名",
  "login.password": "密码",
  "login.submit": "登录",
  "login.submitting": "正在登录…",
  "login.invalid": "用户名或密码错误",
  "login.tooMany": "登录失败次数过多，请几秒后再试。",
  "login.tooManyIn_one": "登录失败次数过多，请 {secs} 秒后再试。",
  "login.tooManyIn_other": "登录失败次数过多，请 {secs} 秒后再试。",
  "login.failed": "登录失败（{status}）",
  "login.unreachable": "无法连接到服务器",
  "login.cookieRefused":
    "此浏览器没有保存网关的登录 Cookie，因此无法登录。请检查前面的反向代理是否转发 Cookie，以及此网站是否允许设置 Cookie。",
  "pin.loggedIn": "此浏览器已登录。",
  "pin.continue": "继续",
  "pin.hint":
    "输入 zDesk TUI 访问面板中显示的 6 位 PIN，格式为 123-456 或 123456。",
  "pin.label": "PIN",
  "pin.refusal.sixDigits": "PIN 是 6 位数字。",
  "pin.refusal.wrong_one": "PIN 不正确。再输错 {left} 次，它将被作废。",
  "pin.refusal.wrong_other": "PIN 不正确。再输错 {left} 次，它将被作废。",
  "pin.refusal.used":
    "此 PIN 已让一个浏览器登录。在 zDesk TUI 中按 P 获取新的 PIN。",
  "pin.refusal.withdrawn":
    "输错 {after} 次后，此 PIN 已被作废。在 zDesk TUI 中按 P 获取新的 PIN。",
  "pin.refusal.expired": "此 PIN 已过期。在 zDesk TUI 中按 P 获取新的 PIN。",

  // Instances.tsx: the TUI control plane's landing page.
  "instances.heading": "zDesk 实例",
  "instances.hint": "在 zDesk TUI 中启动和停止实例。",
  "instances.noneBefore": "没有实例。在 TUI 中按 ",
  "instances.noneAfter": " 创建一个。",
  "instances.answered": "控制平面返回了 {status}",
  "instances.state.stopped": "已停止",
  "instances.state.starting": "正在启动",
  "instances.state.running": "运行中",
  "instances.state.exited": "已退出",
  "instances.state.failed": "失败",

  // FloatingMenu.tsx: the session's menu, its Info card and its Help.
  "menu.dpi": "{dpi} dpi",
  "menu.remoteSize": "{w}×{h}，{density}（{dpi}）",
  "menu.viewOnly.menu": "菜单打开期间仅供查看",
  "menu.viewOnly.clipboard": "剪贴板打开期间仅供查看",
  "menu.display": "显示器",
  "menu.display.title": "选择要查看远程的哪个显示器",
  "menu.display.hide": "隐藏显示器",
  "menu.display.tabTitle": "在单独的浏览器标签页中显示 {display}",
  "menu.display.open": "打开 {display} ↗",
  "menu.fullscreen": "全屏",
  "menu.fullscreen.leave": "退出全屏",
  "menu.fullscreen.immersive": "沉浸式全屏",
  "menu.fullscreen.leaveTitle": "回到窗口；浏览器和这台电脑收回各自的快捷键",
  "menu.fullscreen.immersiveTitle":
    "填满屏幕，并让 Super、Alt+Tab 和浏览器自己的组合键发送到远程。按住 Esc 退出",
  "menu.fullscreen.plainTitle":
    "让远程桌面填满屏幕。此浏览器没有 Keyboard Lock，因此 Super、Alt+Tab 和浏览器自己的组合键仍留在这台电脑上。按 Esc 退出",
  "menu.window": "窗口",
  "menu.window.title": "调整此应用窗口的尺寸，使其内容区域与远程桌面完全一致",
  "menu.window.sizeTo": "调整为 {w}×{h}",
  "menu.window.waiting": "正在等待桌面尺寸",
  "menu.audio": "音频",
  "menu.audio.title": "在此浏览器中播放远程的声音",
  "menu.audio.mute": "静音",
  "menu.audio.unmute": "取消静音",
  "menu.macKeyboard": "Mac 键盘",
  "menu.macKeys.on": "Mac 按键转换：开",
  "menu.macKeys.off": "Mac 按键转换：关",
  "menu.macKeys.notApplicable": "Mac 按键转换：不适用",
  "menu.macKeys.macRemoteTitle":
    "远程是 Mac，因此 Command 组合键按 Command 发送",
  "menu.macKeys.title":
    "把 ⌘A ⌘C ⌘F ⌘P ⌘S ⌘V ⌘X ⌘Z 作为 Ctrl 组合键发送到远程，单独的 ⌘ 作为 Windows 键发送。浏览器会自己保留 ⌘W、⌘T、⌘N、⌘L、⌘O 和 ⌘R。",
  "menu.clipboard": "剪贴板",
  "menu.clipboard.title": "读写远程的剪贴板",
  "menu.clipboard.fetching": "正在获取…",
  "menu.clipboard.hide": "隐藏剪贴板",
  "menu.info": "信息",
  "menu.info.title":
    "此会话的显示器、密度、渲染方案和解码器；快捷键和手势见“帮助”",
  "menu.keyboard": "软键盘",
  "menu.keyboard.hide": "隐藏键盘",
  "menu.endSession": "结束会话",
  "menu.endSession.title": "断开连接并返回目标选择器",
  "menu.logout": "退出登录",
  "menu.close": "关闭",
  "menu.backToInfo": "返回信息",
  "info.thisSession": "此会话",
  "info.remoteDesktop": "远程桌面",
  "info.remoteDesktop.waiting": "正在等待远程桌面",
  "info.thisBrowser": "此浏览器",
  "info.thisBrowser.density": "{density}（{dpi}）",
  "info.connection": "连接",
  "info.render": "渲染",
  "info.audio": "音频",
  "info.camera": "摄像头",
  "info.microphone": "麦克风",
  "info.videoDecoder": "视频解码器",
  "info.hostPicture": "主机画面",
  "info.displays": "显示器",
  "info.displays.current": "{display}（当前）",
  "info.displays.onThisPage": "在此页面",
  "info.displays.openInTab": "在新标签页中打开 ↗",
  "help.title": "帮助",
  "help.shortcuts": "快捷键",
  "help.hideMenu": "隐藏或显示此菜单",
  "help.appWindow": "让此窗口接收所有快捷键",
  "help.appWindowHow":
    "Chrome 菜单 → 将页面作为应用安装。之后 ⌘W、Ctrl+W 和 ⌘T 都会发送到远程",
  "help.immersive.everyKey": "发送所有按键，包括 Super 和 Alt+Tab",
  "help.immersive.everyKeyHow":
    "菜单 → 沉浸式全屏。Chrome 自己的全屏（缩放栏旁的 ⛶ 或 F11）看起来一样，但做不到这一点",
  "help.immersive.fill": "让远程桌面填满屏幕",
  "help.immersive.fillHow":
    "菜单 → 全屏。此浏览器没有 Keyboard Lock，因此 Super、Alt+Tab 和浏览器自己的组合键仍留在这台电脑上",
  "help.immersive.leave": "退出沉浸式全屏",
  "help.immersive.leaveHow": "按住 Esc，或再次点击同一个菜单按钮",
  "help.fullscreen.leave": "退出全屏",
  "help.fullscreen.leaveHow": "按 Esc，或再次点击同一个菜单按钮",
  "help.macKeys": "Mac 按键转换",
  "help.macKeys.whileOn": "开启时",
  "help.macKeys.chords": "⌘A ⌘C ⌘F ⌘P ⌘S ⌘V ⌘X ⌘Z 作为 Ctrl 组合键到达",
  "help.macKeys.whileOff": "关闭时",
  "help.macKeys.asPressed": "每个按键都按原样到达",
  "help.macKeys.alone": "单独按 ⌘",
  "help.macKeys.windowsKey": "作为 Windows 键到达",
  "help.macKeys.kept": "由此浏览器保留",
  "help.macKeys.macRemote": "远程为 Mac 时",
  "help.macKeys.notApplicable": "不适用：⌘ 按 ⌘ 发送",
  "help.altKeys": "Mac 远程的按键",
  "help.altKeys.leftAlt": "左 Alt",
  "help.altKeys.leftAltEffect": "作为 ⌘ 到达，所以 Alt+C 是复制",
  "help.altKeys.windowsKey": "Windows 键",
  "help.altKeys.windowsKeyEffect": "作为 ⌘ 到达",
  "help.altKeys.rightAlt": "右 Alt",
  "help.altKeys.rightAltEffect": "作为 ⌥ 到达",
  "help.altKeys.leftOption": "左 ⌥",
  "help.altKeys.leftOptionEffect": "此键盘上没有，请用右 Alt",
  "help.gestures": "触控手势",
  "help.gesture.tap": "轻点",
  "help.gesture.tapAction": "左键单击",
  "help.gesture.doubleTapHold": "轻点两下并按住",
  "help.gesture.doubleTapHoldAction": "抓取，然后拖动",
  "help.gesture.drag": "单指拖动",
  "help.gesture.dragAction": "移动光标并平移",
  "help.gesture.twoFingerTap": "双指轻点",
  "help.gesture.twoFingerTapAction": "右键单击",
  "help.gesture.pinch": "双指捏合",
  "help.gesture.pinchAction": "缩放",
  "help.gesture.swipe": "双指滑动",
  "help.gesture.swipeAction": "滚动",

  // DisplayMenu.tsx and DisplayPanel.tsx: a display's tab and the display picker.
  "display.label.virtual": "虚拟显示器",
  "display.label.all": "所有显示器",
  "display.detail.tabs": "每个显示器一个浏览器标签页",
  "display.detail.size": "{width}×{height}",
  "display.detail.scaled": "{width}×{height}，{scale}x",
  "display.numbered": "显示器 {display}",
  "display.disconnect": "断开连接",
  "display.disconnect.title": "不再在此标签页中显示此显示器",
  "display.picker.close": "关闭显示器选择器",
  "display.picker.openInTab": "在新标签页中打开 {display} ↗",

  // targetChoices.ts: what a session is started with, under its target at the picker.
  "choice.rdpGraphics": "始终直通",
  "choice.rdpGraphics.note":
    "此目标开启了 egfx，因此每个会话都会直通主机的图形管道：由此浏览器合成，或在 H.264 全屏下作为视频播放。",
  "choice.rdpGraphics.blocked":
    "此浏览器既无法合成此目标始终直通的主机图形管道，也无法播放其 H.264 全屏：合成需要 WebGL 2 和跨源隔离的页面，全屏需要能解码主机 H.264 的 VideoDecoder。请换用能做到的浏览器，或使用禁用了 egfx 的目标。",
  "choice.noComposing":
    "此浏览器无法合成主机的图形管道：这需要 WebGL 2 和跨源隔离的页面。",
  "choice.noLossless":
    "此页面无法解码 wlshare 的无损图块：这需要 WebGL 2 和跨源隔离的页面。",
  "choice.noWlsharePicture":
    "此浏览器无法解码 wlshare 的任何画面：它的 H.264 视频（4:2:0 或 4:4:4）、需要 WebGL 2 和跨源隔离页面的无损图块，以及运动图块的 H.264。请换用能解码的浏览器，或为同一服务器使用普通的 vnc 目标，它以图块发送。",
  "choice.noApplePicture":
    "此浏览器无法解码 Mac 的任一种画面，即它的 HEVC 或 H.264，而此目标只发送这两种。请换用能解码的浏览器，或使用 Mac 屏幕共享的标准模式。",
  "choice.noHevc.page":
    "此浏览器不能解码 Mac 的 HEVC，此页面也无法自行解码：这需要 WebCodecs、支持 Display P3 的 WebGL 2、WebAssembly SIMD 和跨源隔离的页面。",
  "choice.noHevc.gateway":
    "此浏览器不能解码 Mac 的 HEVC，而此网关也没有提供可供此页面解码的解码器。",
  "choice.appleMedia": "HEVC，直通",
  "choice.appleMedia.note":
    "Mac 自己的 4:4:4 画面。推荐，画质最佳。Safari 可能以减半的色彩（4:2:0）显示；桌面版 Chrome 和 Edge 在能解码此 HEVC 时会保留完整色彩。",
  "choice.appleH264": "H.264（beta），直通",
  "choice.appleH264.note":
    "Mac 自己的 4:2:0 画面，由浏览器自己的解码器解码。用于兼容。",
  "choice.appleH264.none": "此浏览器没有能解码 Mac H.264 的视频解码器。",
  "choice.appleAdaptive": "Apple 的 Adaptive，直通",
  "choice.appleAdaptive.note":
    "Mac 自己的 Adaptive 质量，与 Apple 查看器相同：先粗略绘制再细化，在任何链路上都一样，链路较慢时更新较少。由此页面解码，从不无损。",
  "choice.wlshareVideo": "视频",
  "choice.wlshareVideo.note":
    "wlshare 对整个桌面的 H.264，适应此浏览器的链路：链路较慢时画面先变粗，再减少帧数，桌面静止后画面会细化。主机处理器负担轻，主机有硬件编码器时由其编码，但文字可能不够清晰。适用于任何链路；从不无损。",
  "choice.wlshareVideo.none":
    "此浏览器没有能解码 wlshare 视频 H.264 的视频解码器。",
  "choice.wlshare444": "视频 4:4:4（alpha）",
  "choice.wlshare444.note":
    "wlshare 的 4:4:4 视频，每个像素都有色彩采样，与视频一样适应此浏览器的链路：链路较慢时画面先变粗，再减少帧数，桌面静止后画面会细化。文字比视频更清晰。wlshare 的编码代理运行在 Mac 上、且此浏览器能解码 4:4:4 的 HEVC（原生或在此页面中）时，编码为一路 HEVC 流，由 Mac 的硬件编码，由一个解码器解码；如果浏览器的解码器会将 HEVC 的色彩减半（Safari 可能如此），则改为收到 H.264。否则编码为三路 H.264 流，画面的每个平面各一路，主机有硬件 H.264 编码器时由其编码，否则使用 libx264；只有黑白变化时只发送亮度那一路；由此浏览器的三个视频解码器解码，再用 WebGL 2 合成。从不无损。",
  "choice.wlshare444.none":
    "此浏览器无法显示 wlshare 的 4:4:4 视频：这需要能解码其 H.264 的视频解码器，以及 WebGL 2。",
  "choice.wlshareMotion": "逐渐无损",
  "choice.wlshareMotion.note":
    "wlshare 自己的图块：桌面静止处为无损 WebP，只有运动处为 H.264（主机有硬件编码器时由其编码，否则用 libx264），停止后再次无损。最终画面无损，但字节数是视频的数倍：建议使用 Wi-Fi 或更好的连接，不建议在手机或平板上使用。",
  "choice.wlshareMotion.none":
    "此浏览器没有能解码 wlshare 运动区域 H.264 的视频解码器。",
  "choice.wlshareLossless": "完全无损（实验性）",
  "choice.wlshareLossless.note":
    "wlshare 的图块，无论静止还是运动，每个图块都精确无误，不使用视频：静止部分用 RDP 的平面编解码器，与 Windows 主机在 Lossless 策略下的绘制方式相同；运动部分用中值预测器编码，链路较慢时帧数减少。字节数是视频的许多倍：建议使用有线连接，不建议在手机或平板上使用。由此页面解码，不需要视频解码器。",
  "choice.kind.adaptive": "自适应",
  "choice.kind.adaptive.note":
    "适应此浏览器的链路，链路较慢时画面先变粗，再减少帧数：wlshare 的视频（4:2:0 或 4:4:4）。从不无损。",
  "choice.kind.lossless": "无损（需要高带宽）",
  "choice.kind.lossless.note":
    "桌面静止后精确，或始终精确，字节数是自适应画面的许多倍。逐渐无损的画面建议使用 Wi-Fi 或更好的连接，完全无损的画面建议使用有线连接；不建议在手机或平板上使用。",
  "choice.noteSeparator": "",
  "choice.appleFull": "Full 质量，无损（beta）",
  "choice.appleFull.note":
    "Mac 的无损 Full 质量，以无损 PNG 图块发送到此浏览器：每处变化立即精确，链路较慢时更新较少。字节数是 Adaptive 画面的许多倍：不建议在低带宽链路或移动设备上使用，也不建议用于大面积屏幕频繁变化的高速运动画面，例如视频。此浏览器回来后会继续。",
  "choice.gatewayTiles": "无损图块",
  "choice.gatewayTiles.note":
    "网关以无损 PNG 图块发送此桌面：每处变化立即精确，链路较慢时更新较少。不建议在低带宽链路或移动设备上使用，也不建议用于大面积屏幕频繁变化的高速运动画面，例如视频。",
  "choice.size.window": "此窗口的尺寸",
  "choice.size.window.note": "桌面随窗口的变化而变化。",
  "choice.size.screen": "此屏幕的尺寸",
  "choice.size.screen.note": "只在横屏时请求一次，旋转不会改变它。",
  "choice.size.remote": "远程自身的尺寸",
  "choice.size.remote.note": "此目标以其服务器的尺寸显示。",
  "choice.size.points": "{w}×{h}",
  "choice.size.default": "{w}×{h}（默认）",
  "choice.size.configured.note": "为此目标设置的尺寸，桌面保持此尺寸。",
  "choice.size.default.note": "默认尺寸，桌面保持此尺寸。",
  "choice.sound": "声音",
  "choice.sound.note": "获取远程的声音并在这里播放。",
  "choice.sound.noDecoder": "此浏览器没有可用来播放的 WebCodecs AudioDecoder。",
  "choice.sound.opus.note": "压缩音频，最高 192 kbit/s，链路跟不上时会降低。",
  "choice.sound.flac.note": "无损，音乐约每秒 1 兆比特。适用于局域网。",
  "choice.sound.flac.none": "此浏览器的 AudioDecoder 不能解码 FLAC。",
  "choice.camera": "摄像头（实验性）",
  "choice.camera.note":
    "在会话期间为远程提供一个 H.264 摄像头。远程有程序使用摄像头时，此浏览器的摄像头才会打开。适用于通话。",
  "choice.microphone": "麦克风（实验性）",
  "choice.microphone.note":
    "在会话期间为远程提供一个麦克风，以语音 Opus 发送。远程有程序录音时，此浏览器的麦克风才会打开。适用于通话或录音。",
  "choice.view.one": "一次一个（beta）",
  "choice.view.one.note":
    "先显示主屏幕，其他屏幕在显示器菜单中，使用下方选择的画面。",
  "choice.view.combined": "合并显示（alpha）",
  "choice.view.combined.note":
    "同时显示所有屏幕，相当于 Apple 查看器的 Combined Display，使用下方选择的画面。最适合能放进一个窗口的两块屏幕。",
  "choice.placement.right": "右侧",
  "choice.placement.left": "左侧",
  "choice.placement.top": "上方",
  "choice.placement.bottom": "下方",
  "choice.pipeline.noDecoder": "此浏览器没有能解码主机 H.264 的 VideoDecoder。",
  "choice.pipeline.highQuality": "高质量",
  "choice.pipeline.highQuality.note":
    "管道中除 H.264 以外的编解码器，由此页面合成。按帧率自适应：链路较慢时帧数减少，但画面不会变粗。主机策略为 Lossless 时完全精确，否则大部分一开始就是完整质量，其余部分在静止后片刻内变清晰。",
  "choice.pipeline.desktop": "H.264 全屏（beta）",
  "choice.pipeline.desktop.note":
    "整个桌面以 H.264 发送，由主机适应链路，由此浏览器自己的视频解码器播放，页面中不合成图形管道：三者中内存和处理器占用最少。主机在 GPU 上编码 H.264 时为全色度（4:4:4），其两幅画面由此页面用 WebGL 2 还原。推荐在手机或平板上使用。",
  "choice.pipeline.region": "H.264 区域（alpha）",
  "choice.pipeline.region.note":
    "桌面像视频一样运动的地方用 H.264，其他地方用管道的其他编解码器，两者都适应链路：H.264 按码率调整，其余部分在链路跟不上时先变粗。由此页面配合视频解码器合成，三者中内存占用最多：不建议在手机或平板上使用。",

  // TargetPicker.tsx: the target picker.
  "common.reload": "重新加载",
  "common.connecting": "正在连接…",
  "picker.loadFailed": "无法加载目标",
  "picker.backToTargets": "返回目标",
  "picker.heading": "选择目标",
  "picker.loading": "正在加载目标…",
  "picker.none": "没有配置任何目标。",
  "picker.size": "尺寸",
  "picker.secondDisplay": "第二个显示器",
  "picker.passthrough": "直通",
  "picker.start": "开始",
  "picker.displays": "显示器",
  "picker.picture": "画面",
  "picker.soundFormat": "声音格式",
  "picker.graphics": "图形",
  "picker.about": "关于“{option}”",

  // throughput.ts: the throughput view's ranges, units and errors.
  "throughput.socket.session": "会话",
  "throughput.socket.audio": "音频",
  "throughput.socket.camera": "摄像头",
  "throughput.socket.mic": "麦克风",
  "throughput.unit.seconds": "秒",
  "throughput.unit.minutes": "分钟",
  "throughput.unit.hours": "小时",
  "throughput.unit.days": "天",
  "throughput.range.all": "全部保留的记录",
  "throughput.range.last.seconds_one": "最近 {amount} 秒",
  "throughput.range.last.seconds_other": "最近 {amount} 秒",
  "throughput.range.last.minutes_one": "最近 {amount} 分钟",
  "throughput.range.last.minutes_other": "最近 {amount} 分钟",
  "throughput.range.last.hours_one": "最近 {amount} 小时",
  "throughput.range.last.hours_other": "最近 {amount} 小时",
  "throughput.range.last.days_one": "最近 {amount} 天",
  "throughput.range.last.days_other": "最近 {amount} 天",
  "throughput.notRecording": "此网关没有记录吞吐量",
  "throughput.loadFailedStatus": "无法加载吞吐量（HTTP {status}）",
  "throughput.loadFailed": "无法加载吞吐量",
  "throughput.span.seconds": "{n} 秒",
  "throughput.span.minutes": "{n} 分钟",
  "throughput.span.hours": "{n} 小时",
  "throughput.span.days": "{n} 天",
  "throughput.noTarget": "无目标（选择器）",

  // ThroughputPanel.tsx: the throughput view.
  "throughput.title": "吞吐量",
  "throughput.hint":
    "此浏览器与网关之间的速率，按目标和 WebSocket 区分，单位为比特每秒，由网关每秒采样一次。",
  "throughput.tileSub": "平均 {mean}，峰值 {peak}，{range}",
  "throughput.now": "现在",
  "throughput.secondsAgo": "{secs} 秒前",
  "throughput.spanAgo": "{span}前",
  "throughput.scale": "刻度：0 – {top}",
  "throughput.scaleAveraged": "每 {step}平均 · 刻度：0 – {top}",
  "throughput.chartLabel": "{name}，{range}，平均 {mean}，峰值 {peak}",
  "throughput.notRead": "未读取",
  "throughput.rateNow": "当前速率",
  "throughput.toBrowser": "发往浏览器",
  "throughput.fromBrowser": "来自浏览器",
  "throughput.apply": "应用",
  "throughput.timeRange": "时间范围",
  "throughput.custom": "自定义…",
  "throughput.between": "时间段…",
  "throughput.last": "最近",
  "throughput.amount": "数量",
  "throughput.unit": "单位",
  "throughput.from": "从",
  "throughput.to": "到",
  "throughput.start": "开始时间",
  "throughput.end": "结束时间",
  "throughput.target": "目标",
  "throughput.allTargets": "所有目标",
  "throughput.socket": "套接字",
  "throughput.allSockets": "所有套接字",
  "throughput.resume": "继续",
  "throughput.pause": "暂停",

  // ClipboardPanel.tsx: the clipboard panel.
  "clipboard.close": "关闭剪贴板",
  "clipboard.meta.unknown": "未知",
  "clipboard.meta.length": "长度 {bytes}B",
  "clipboard.meta.limit": "上限 {bytes}B",
  "clipboard.meta.at": "时间 {at}",
  "clipboard.nothingToCopy": "没有可复制的内容",
  "clipboard.tooLargeNotice": "远程剪贴板太大，无法传输",
  "clipboard.enterFirst": "请先显示或输入剪贴板文本",
  "clipboard.sent": "剪贴板已发送到远程",
  "clipboard.sentUnconfirmed": "已发送，但此服务器可能会忽略",
  "clipboard.sending": "正在发送…",
  "clipboard.sentNoConfirm": "已发送。远程不会确认是否收到",
  "clipboard.sendRefused": "远程没有接受剪贴板",
  "clipboard.sendNoAnswer": "远程没有应答，可能没有收到剪贴板",
  "clipboard.copied": "剪贴板已复制",
  "clipboard.copyRefused": "此浏览器拒绝了复制",
  "clipboard.tooLargeLabel": "远程剪贴板太大；切换到输入",
  "clipboard.tooLarge": "太大，无法传输。请在远程少复制一些，或点击后输入",
  "clipboard.revealLabel": "显示远程剪贴板内容",
  "clipboard.reveal": "点击任意处显示",
  "clipboard.text": "剪贴板文本",
  "clipboard.tooLong": "太长：{bytes} 字节，上限为 {limit}",
  "clipboard.send": "发送",
  "clipboard.copy": "复制",
  "clipboard.unconfirmed": "此服务器没有声明剪贴板，文本可能无法传输。",
  "clipboard.count": "{bytes} / {limit} 字节",

  // SoftKeyboardPanel.tsx: the soft keyboard. Key caps are keys' names and stay as they are.
  "keyboard.left": "左",
  "keyboard.up": "上",
  "keyboard.down": "下",
  "keyboard.right": "右",
  "keyboard.sticky": "粘滞",
  "keyboard.stickyModifiers": "粘滞修饰键",
  "keyboard.drag": "拖动软键盘",
  "keyboard.close": "关闭软键盘",

  // floatingButton.tsx: the menu's button.
  "menu.button.title": "{shortcut} 可隐藏此按钮",
  "menu.button.open": "打开菜单",
  "menu.button.close": "关闭菜单",

  // RemoteDesktop.tsx: the session's status, its notices over the desktop, and its banner.
  "status.connected": "正在连接远程桌面…",
  "status.reconnecting": "正在重新连接…",
  "status.busy": "会话正在使用中",
  "status.takenOver": "会话已被接管",
  "status.failed": "无法打开会话",
  "status.unavailable": "显示器不可用",
  "status.idle": "未连接",
  "status.stale": "页面已过期",
  "status.display.takenOver": "显示器已被接管",
  "status.display.busy": "显示器正在使用中",
  "status.busy.hint": "此桌面已在另一个浏览器中打开。",
  "status.display.busy.hint":
    "显示器 {display} 已在另一个标签页中打开，一次只能在一个标签页中显示。",
  "status.takeOver": "接管",
  "status.retry": "重试",
  "status.idle.hint":
    "显示器 {display} 没有在此标签页中显示。连接后即可在这里显示。",
  "status.connect": "连接",
  "status.takenOver.hint": "另一个浏览器接管了此会话。",
  "status.display.takenOver.hint": "另一个标签页接管了显示器 {display}。",
  "status.takeBack": "收回",
  "status.oversize": "太大，无法显示",
  "status.oversize.why":
    "远程发送的远程桌面为 {w}×{h} 像素，超出了其视频流能承载的 3840×2400。",
  "status.oversize.choose": "选择一个显示器单独显示：",
  "status.oversize.wait": "在远程桌面变小之前，无法显示任何内容。",
  "status.notResponding.remote": "远程没有响应",
  "status.notResponding.gateway": "网关没有响应",
  "status.notResponding.hint": "恢复响应前，输入会暂缓发送。",
  "status.pageAway": "会话所在的标签页已关闭或断开连接",
  "status.pageAway.hint": "该标签页离开满一分钟后若仍未恢复，会话就会结束。",
  "status.resizing": "正在调整尺寸…",
  "status.screenUnavailable": "屏幕不可用",
  "status.screenUnavailable.hint":
    "正在等待 Mac 的画面。画面恢复前，输入会暂缓发送。",
  "status.withheld": "此尺寸下没有画面",
  "status.withheld.anySized":
    "Mac 不发送 {w}×{h} 显示器的画面。请调整窗口尺寸，换一个尺寸试试。",
  "status.withheld.any":
    "Mac 不发送此尺寸显示器的画面。请调整窗口尺寸，换一个尺寸试试。",
  "status.withheld.hevcSized":
    "Mac 不发送 {w}×{h} 显示器的 H.264 画面。请调整窗口尺寸，换一个尺寸试试，或以 HEVC 启动会话。",
  "status.withheld.hevc":
    "Mac 不发送此尺寸显示器的 H.264 画面。请调整窗口尺寸，换一个尺寸试试，或以 HEVC 启动会话。",
  "video.outOfMemory.newTab":
    "此页面内存不足，而在此设备上重新加载并不能释放内存。请关闭此标签页，在新标签页中打开此页面以重新开始会话。",
  "video.outOfMemory.reload":
    "此页面内存不足。重新加载即可释放内存；会话保持连接，并会恢复。",

  // framePainter.ts and videoDecoder.ts: why the picture stopped, in the banner over the desktop.
  "video.reconnect": "请重新加载页面以重新连接。",
  "video.composeFailed":
    "此浏览器无法合成主机的图形（{why}）。在开始前于“图形”下选择 H.264 全屏，会作为视频播放，不在这里合成，所需内存也更少。{reconnect}",
  "video.standardFailed": "此浏览器无法解码 Mac 的画面（{why}）。{reconnect}",
  "video.presentFailed": "此浏览器无法呈现解码后的画面（{why}）。{reconnect}",
  "video.compositorFailed": "此浏览器无法加载图形合成器（{why}）。",
  "video.displayFailed": "此浏览器无法显示显示器 {display} 的画面（{why}）。",
  "video.displayEnded":
    "此浏览器无法显示显示器 {display} 的画面（{why}）。{reconnect}",
  "video.mirrorEnded": "此浏览器无法显示该显示器的画面（{why}）。{reconnect}",
  "video.refused.hevc": "Mac 的 HEVC",
  "video.noOwnDecoder":
    "此浏览器自己的解码器不支持 {what}，而此页面也无法运行自己的解码器：这需要 WebGL 2 和跨源隔离的页面。",
  "video.noDecoder": "此浏览器无法解码视频。",
  "video.refused": "此浏览器无法解码此目标发送的视频（{decode}）。",
  "video.decoderFailed": "此浏览器的视频解码器出错（{why}）。",
  "video.frameRefused": "此浏览器的视频解码器拒绝了一帧（{why}）。",

  // useRemoteDesktop.ts: why a session, a display's tab or a device did not start.
  "session.noAnswer": "服务器没有响应",
  "session.answered": "服务器返回了 {status}",
  "session.unreadable": "无法读取服务器的响应",
  "session.noCamera": "此浏览器无法提供摄像头",
  "session.noMicrophone": "此浏览器无法提供麦克风",
  "session.noAudio": "此浏览器无法播放远程音频",
  "session.tab.noSession":
    "此浏览器没有打开的会话。请先在另一个标签页中开始一个会话。",
  "session.tab.notShown":
    "只有在提供“所有显示器”的目标上，并在会话的显示器菜单中选中它时，显示器 {display} 才会在这里显示。",

  // gatewayVersion.ts: a page that outlived its gateway.
  "version.unstated":
    "此页面的版本为 v{page}，而网关没有说明其版本。请重新加载页面。",
  "version.mismatch":
    "此页面的版本为 v{page}，而网关为 v{gateway}。请重新加载页面。",

  // cameraSender.ts: why the camera offered to the remote is not working, in the Info card.
  "camera.notAllowed": "此浏览器未获准使用摄像头；请在网站设置中允许",
  "camera.none": "此浏览器没有可提供的摄像头",
  "camera.busy": "无法打开摄像头；可能有其他程序正在使用",
  "camera.notOpened": "无法打开摄像头",
  "camera.noTrack": "摄像头没有产生视频轨道",
  "camera.noEncoder": "此浏览器没有 VideoEncoder",
  "camera.noProcessor":
    "此浏览器无法读取摄像头画面（没有 MediaStreamTrackProcessor）",
  "camera.noCapture": "此浏览器不提供摄像头采集",
  "camera.cannotEncode": "此浏览器无法以 {width}x{height} 编码 {codec}",
  "camera.notEncoded": "无法编码摄像头画面",
  "camera.captureFailed": "摄像头采集失败",
  "camera.stopped": "摄像头已停止",
  "camera.notCarried": "此目标不支持摄像头",

  // micSender.ts: the same, for the microphone.
  "mic.notAllowed": "此浏览器未获准使用麦克风；请在网站设置中允许",
  "mic.none": "此浏览器没有可提供的麦克风",
  "mic.busy": "无法打开麦克风；可能有其他程序正在使用",
  "mic.notOpened": "无法打开麦克风",
  "mic.noTrack": "麦克风没有产生音频轨道",
  "mic.noEncoder": "此浏览器没有 AudioEncoder",
  "mic.noProcessor":
    "此浏览器无法读取麦克风音频（没有 MediaStreamTrackProcessor）",
  "mic.noCapture": "此浏览器不提供麦克风采集",
  "mic.cannotEncode": "此浏览器无法将麦克风音频编码为 Opus",
  "mic.notEncoded": "无法编码麦克风音频",
  "mic.captureFailed": "麦克风采集失败",
  "mic.stopped": "麦克风已停止",
  "mic.notCarried": "此目标不支持麦克风",

  // audioPlayer.ts: why the sound stopped.
  "audio.cannotDecode": "此浏览器无法解码网关发送的 {codec} 音频。",
  "audio.decoderFailed": "此浏览器的音频解码器出错。",

  // appleMedia.ts: a High Performance Mac's sound this browser cannot play.
  "audio.aacEldUndecoded": "此浏览器不能解码 Mac 的 AAC-ELD 声音。",
};
