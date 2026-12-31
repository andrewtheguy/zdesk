// The page's words in Traditional Chinese, translated from the English (en.ts)
// and not converted from the Simplified: each keeps its own vocabulary (閘道, 設定,
// 工作階段, 檔案). Typed against the English keys, so a missing one fails the build.

import type { Messages } from "./index.ts";

export const zhTW: Messages = {
  // preflight.ts: the page refusing to start without a secure context.
  "boot.insecure.heading": "這個閘道需要安全連線",
  "boot.insecure.why":
    "遠端桌面的視訊、音訊、剪貼簿和鍵盤都需要安全環境（secure context）。",
  "boot.insecure.ways":
    "請透過 HTTPS、透過連到 localhost 的 SSH 通道，或在 http://localhost 存取。",

  // mediaLabel.ts: the Info card's Audio, Camera, Microphone and Video rows.
  "audio.noDecoder":
    "這個瀏覽器沒有 WebCodecs AudioDecoder，無法播放遠端的聲音。",
  "audio.block.decoder": "不支援音訊",
  "audio.block.aacEld": "不支援 AAC-ELD",
  "audio.block.aacEldReason": "這個瀏覽器無法解碼 Mac 的 AAC-ELD 聲音。",
  "media.khz": "{rate} kHz",
  "media.mono": "單聲道",
  "media.stereo": "立體聲",
  "media.channels": "{count} 聲道",
  "media.audioStream": "{codec} · {rate} {channels} · {whose}",
  "media.passthrough": "由遠端直通",
  "media.encodedByGateway": "由閘道編碼",
  "info.audio.unsupported": "這個瀏覽器不支援",
  "info.audio.aacEldUnsupported": "AAC-ELD，這個瀏覽器不支援",
  "info.audio.none": "這個工作階段沒有聲音",
  "info.audio.stopped": "已停止：{error}",
  "info.audio.muted": "已靜音",
  "info.audio.waiting": "正在等待音訊格式",
  "info.device.notOffered": "這個工作階段未提供",
  "info.device.notPlugged": "未接上：{error}",
  "info.device.plugging": "正在接上",
  "info.device.pluggedBut": "已接上，但{error}",
  "info.device.pluggedIdle": "已接上；{idle}",
  "info.camera.inUse": "遠端正在使用",
  "info.camera.idle": "遠端有應用程式使用攝影機時，才會開啟這個瀏覽器的攝影機",
  "info.mic.inUse": "遠端正在錄音",
  "info.mic.idle": "遠端有應用程式錄音時，才會開啟這個瀏覽器的麥克風",
  "info.waitingForTarget": "正在等待目標",
  "info.hostPicture.nothing": "尚未繪製任何內容",
  "info.hostPicture.lossless": "無損（{codecs}）",
  "info.hostPicture.h264Chroma": "H.264 為 {chroma}",
  "info.hostPicture.lossy": "有損（{codecs}）：主機的影像品質原則不是 Lossless",
  "info.video.standard": "未使用：Mac 的 Adaptive 畫面由這個頁面解碼",
  "info.video.oversize": "未使用：桌面超出其視訊串流能承載的大小",
  "info.video.waiting": "正在等待視訊格式",
  "info.video.composed": "未使用：主機的圖形管線由這個瀏覽器合成",
  "info.video.regions":
    "圖塊：桌面移動處為 H.264 區域（{regions}），靜止處為靜態圖塊 · 由遠端直通 · 由瀏覽器原生解碼器解碼",
  "info.video.tiles": "未使用：圖塊是由這個頁面解碼的影像",
  "info.video.stream": "{decode} · 由遠端直通 · {decoder}",
  "info.video.streamStrips":
    "{decode} · 由遠端直通，分成 {count} 條 · {decoder}",
  "info.video.softwareDecoder": "由這個頁面的 WebAssembly 解碼器解碼",
  "info.video.nativeDecoder": "由瀏覽器原生解碼器解碼",
  "info.video.nativeDecoderHalved":
    "由瀏覽器原生解碼器解碼，其 4:4:4 色彩只以 4:2:0 顯示",

  // connectionLabel.ts: the Info card's Connection row.
  "connection.ard": "Apple 螢幕共享，標準模式",
  "connection.ardHighPerformance": "Apple 螢幕共享，高效能模式",

  // Login.tsx and PinLogin.tsx: the logins.
  "login.checking": "正在檢查驗證狀態…",
  "login.username": "使用者名稱",
  "login.password": "密碼",
  "login.submit": "登入",
  "login.submitting": "正在登入…",
  "login.invalid": "使用者名稱或密碼錯誤",
  "login.tooMany": "登入失敗次數過多，請過幾秒再試。",
  "login.tooManyIn_one": "登入失敗次數過多，請在 {secs} 秒後再試。",
  "login.tooManyIn_other": "登入失敗次數過多，請在 {secs} 秒後再試。",
  "login.failed": "登入失敗（{status}）",
  "login.unreachable": "無法連線到伺服器",
  "login.cookieRefused":
    "這個瀏覽器沒有保存閘道的登入 Cookie，因此無法登入。請檢查前面的反向代理伺服器是否轉送 Cookie，以及這個網站是否允許設定 Cookie。",
  "pin.loggedIn": "這個瀏覽器已經登入。",
  "pin.continue": "繼續",
  "pin.hint":
    "輸入 zDesk TUI 存取面板中顯示的 6 位數 PIN，格式為 123-456 或 123456。",
  "pin.label": "PIN",
  "pin.refusal.sixDigits": "PIN 是 6 位數字。",
  "pin.refusal.wrong_one": "PIN 不正確。再輸入錯誤 {left} 次，它就會作廢。",
  "pin.refusal.wrong_other": "PIN 不正確。再輸入錯誤 {left} 次，它就會作廢。",
  "pin.refusal.used":
    "這個 PIN 已經讓一個瀏覽器登入。請在 zDesk TUI 中按 P 取得新的 PIN。",
  "pin.refusal.withdrawn":
    "輸入錯誤 {after} 次後，這個 PIN 已作廢。請在 zDesk TUI 中按 P 取得新的 PIN。",
  "pin.refusal.expired":
    "這個 PIN 已過期。請在 zDesk TUI 中按 P 取得新的 PIN。",

  // Instances.tsx: the TUI control plane's landing page.
  "instances.heading": "zDesk 執行個體",
  "instances.hint": "在 zDesk TUI 中啟動和停止執行個體。",
  "instances.noneBefore": "沒有執行個體。在 TUI 中按 ",
  "instances.noneAfter": " 建立一個。",
  "instances.answered": "控制平面回應了 {status}",
  "instances.state.stopped": "已停止",
  "instances.state.starting": "啟動中",
  "instances.state.running": "執行中",
  "instances.state.exited": "已結束",
  "instances.state.failed": "失敗",

  // FloatingMenu.tsx: the session's menu, its Info card and its Help.
  "menu.dpi": "{dpi} dpi",
  "menu.remoteSize": "{w}×{h}，{density}（{dpi}）",
  "menu.viewOnly.menu": "選單開啟時僅供檢視",
  "menu.viewOnly.clipboard": "剪貼簿開啟時僅供檢視",
  "menu.display": "顯示器",
  "menu.display.title": "選擇要檢視遠端的哪個顯示器",
  "menu.display.hide": "隱藏顯示器",
  "menu.display.tabTitle": "在獨立的瀏覽器分頁中顯示 {display}",
  "menu.display.open": "開啟 {display} ↗",
  "menu.fullscreen": "全螢幕",
  "menu.fullscreen.leave": "結束全螢幕",
  "menu.fullscreen.immersive": "沉浸式全螢幕",
  "menu.fullscreen.leaveTitle": "回到視窗；瀏覽器和這台電腦會收回各自的快速鍵",
  "menu.fullscreen.immersiveTitle":
    "填滿螢幕，並讓 Super、Alt+Tab 和瀏覽器自己的組合鍵傳到遠端。按住 Esc 即可結束",
  "menu.fullscreen.plainTitle":
    "讓遠端桌面填滿螢幕。這個瀏覽器沒有 Keyboard Lock，因此 Super、Alt+Tab 和瀏覽器自己的組合鍵仍留在這台電腦上。按 Esc 即可結束",
  "menu.window": "視窗",
  "menu.window.title":
    "調整這個應用程式視窗的大小，讓內容區域與遠端桌面完全相同",
  "menu.window.sizeTo": "調整為 {w}×{h}",
  "menu.window.waiting": "正在等待桌面大小",
  "menu.audio": "音訊",
  "menu.audio.title": "在這個瀏覽器中播放遠端的聲音",
  "menu.audio.mute": "靜音",
  "menu.audio.unmute": "取消靜音",
  "menu.macKeyboard": "Mac 鍵盤",
  "menu.macKeys.on": "Mac 按鍵轉換：開",
  "menu.macKeys.off": "Mac 按鍵轉換：關",
  "menu.macKeys.notApplicable": "Mac 按鍵轉換：不適用",
  "menu.macKeys.macRemoteTitle":
    "遠端是 Mac，因此 Command 組合鍵會以 Command 傳送",
  "menu.macKeys.title":
    "將 ⌘A ⌘C ⌘F ⌘P ⌘S ⌘V ⌘X ⌘Z 以 Ctrl 組合鍵傳到遠端，單獨的 ⌘ 則以 Windows 鍵傳送。瀏覽器會自行保留 ⌘W、⌘T、⌘N、⌘L、⌘O 和 ⌘R。",
  "menu.clipboard": "剪貼簿",
  "menu.clipboard.title": "讀寫遠端的剪貼簿",
  "menu.clipboard.fetching": "正在取得…",
  "menu.clipboard.hide": "隱藏剪貼簿",
  "menu.info": "資訊",
  "menu.info.title":
    "這個工作階段的顯示器、密度、轉譯方式和解碼器；快速鍵和手勢請見「說明」",
  "menu.keyboard": "螢幕鍵盤",
  "menu.keyboard.hide": "隱藏鍵盤",
  "menu.endSession": "結束工作階段",
  "menu.endSession.title": "中斷連線並回到目標選擇器",
  "menu.logout": "登出",
  "menu.close": "關閉",
  "menu.backToInfo": "回到資訊",
  "info.thisSession": "這個工作階段",
  "info.remoteDesktop": "遠端桌面",
  "info.remoteDesktop.waiting": "正在等待遠端桌面",
  "info.thisBrowser": "這個瀏覽器",
  "info.thisBrowser.density": "{density}（{dpi}）",
  "info.connection": "連線",
  "info.render": "轉譯",
  "info.audio": "音訊",
  "info.camera": "攝影機",
  "info.microphone": "麥克風",
  "info.videoDecoder": "視訊解碼器",
  "info.hostPicture": "主機畫面",
  "info.displays": "顯示器",
  "info.displays.current": "{display}（目前）",
  "info.displays.onThisPage": "在這個頁面",
  "info.displays.openInTab": "在新分頁中開啟 ↗",
  "help.title": "說明",
  "help.shortcuts": "快速鍵",
  "help.hideMenu": "隱藏或顯示這個選單",
  "help.appWindow": "讓這個視窗接收所有快速鍵",
  "help.appWindowHow":
    "Chrome 選單 → 將網頁安裝為應用程式。之後 ⌘W、Ctrl+W 和 ⌘T 都會傳到遠端",
  "help.immersive.everyKey": "傳送所有按鍵，包括 Super 和 Alt+Tab",
  "help.immersive.everyKeyHow":
    "選單 → 沉浸式全螢幕。Chrome 自己的全螢幕（縮放列旁的 ⛶ 或 F11）看起來一樣，但做不到這點",
  "help.immersive.fill": "讓遠端桌面填滿螢幕",
  "help.immersive.fillHow":
    "選單 → 全螢幕。這個瀏覽器沒有 Keyboard Lock，因此 Super、Alt+Tab 和瀏覽器自己的組合鍵仍留在這台電腦上",
  "help.immersive.leave": "結束沉浸式全螢幕",
  "help.immersive.leaveHow": "按住 Esc，或再按一次同一個選單按鈕",
  "help.fullscreen.leave": "結束全螢幕",
  "help.fullscreen.leaveHow": "按 Esc，或再按一次同一個選單按鈕",
  "help.macKeys": "Mac 按鍵轉換",
  "help.macKeys.whileOn": "開啟時",
  "help.macKeys.chords": "⌘A ⌘C ⌘F ⌘P ⌘S ⌘V ⌘X ⌘Z 會以 Ctrl 組合鍵送達",
  "help.macKeys.whileOff": "關閉時",
  "help.macKeys.asPressed": "每個按鍵都照原樣送達",
  "help.macKeys.alone": "單獨按 ⌘",
  "help.macKeys.windowsKey": "以 Windows 鍵送達",
  "help.macKeys.kept": "由這個瀏覽器保留",
  "help.macKeys.macRemote": "遠端為 Mac 時",
  "help.macKeys.notApplicable": "不適用：⌘ 以 ⌘ 傳送",
  "help.altKeys": "Mac 遠端的按鍵",
  "help.altKeys.leftAlt": "左 Alt",
  "help.altKeys.leftAltEffect": "以 ⌘ 送達，所以 Alt+C 是複製",
  "help.altKeys.windowsKey": "Windows 鍵",
  "help.altKeys.windowsKeyEffect": "以 ⌘ 送達",
  "help.altKeys.rightAlt": "右 Alt",
  "help.altKeys.rightAltEffect": "以 ⌥ 送達",
  "help.altKeys.leftOption": "左 ⌥",
  "help.altKeys.leftOptionEffect": "這個鍵盤上沒有，請改用右 Alt",
  "help.gestures": "觸控手勢",
  "help.gesture.tap": "點一下",
  "help.gesture.tapAction": "按一下左鍵",
  "help.gesture.doubleTapHold": "點兩下並按住",
  "help.gesture.doubleTapHoldAction": "抓取，然後拖曳",
  "help.gesture.drag": "單指拖曳",
  "help.gesture.dragAction": "移動游標並平移",
  "help.gesture.twoFingerTap": "雙指點一下",
  "help.gesture.twoFingerTapAction": "按一下右鍵",
  "help.gesture.pinch": "雙指捏合",
  "help.gesture.pinchAction": "縮放",
  "help.gesture.swipe": "雙指滑動",
  "help.gesture.swipeAction": "捲動",

  // DisplayMenu.tsx and DisplayPanel.tsx: a display's tab and the display picker.
  "display.label.virtual": "虛擬顯示器",
  "display.label.all": "所有顯示器",
  "display.detail.tabs": "每個顯示器一個瀏覽器分頁",
  "display.detail.size": "{width}×{height}",
  "display.detail.scaled": "{width}×{height}，{scale}x",
  "display.numbered": "顯示器 {display}",
  "display.disconnect": "中斷連線",
  "display.disconnect.title": "不再於這個分頁中顯示這個顯示器",
  "display.picker.close": "關閉顯示器選擇器",
  "display.picker.openInTab": "在新分頁中開啟 {display} ↗",

  // targetChoices.ts: what a session is started with, under its target at the picker.
  "choice.rdpGraphics": "一律直通",
  "choice.rdpGraphics.note":
    "這個目標開啟了 egfx，因此每個工作階段都會直通主機的圖形管線：由這個瀏覽器合成，或在 H.264 全螢幕下以視訊播放。",
  "choice.rdpGraphics.blocked":
    "這個瀏覽器既無法合成這個目標一律直通的主機圖形管線，也無法播放其 H.264 全螢幕：合成需要 WebGL 2 和跨來源隔離的頁面，全螢幕則需要能解碼主機 H.264 的 VideoDecoder。請改用做得到的瀏覽器，或使用停用 egfx 的目標。",
  "choice.noComposing":
    "這個瀏覽器無法合成主機的圖形管線：這需要 WebGL 2 和跨來源隔離的頁面。",
  "choice.noLossless":
    "這個頁面無法解碼 wlshare 的無損圖塊：這需要 WebGL 2 和跨來源隔離的頁面。",
  "choice.noWlsharePicture":
    "這個瀏覽器無法解碼 wlshare 的任何畫面：它的 H.264 視訊（4:2:0 或 4:4:4）、需要 WebGL 2 和跨來源隔離頁面的無損圖塊，以及移動圖塊的 H.264。請改用能解碼的瀏覽器，或為同一台伺服器使用一般的 vnc 目標，它會以圖塊傳送。",
  "choice.noApplePicture":
    "這個瀏覽器無法解碼 Mac 的任何一種畫面，也就是它的 HEVC 或 H.264，而這個目標只傳送這兩種。請改用能解碼的瀏覽器，或使用 Mac 螢幕共享的標準模式。",
  "choice.noHevc.page":
    "這個瀏覽器無法解碼 Mac 的 HEVC，這個頁面也無法自行解碼：這需要 WebCodecs、支援 Display P3 的 WebGL 2、WebAssembly SIMD 和跨來源隔離的頁面。",
  "choice.noHevc.gateway":
    "這個瀏覽器無法解碼 Mac 的 HEVC，而這個閘道也沒有提供可讓這個頁面解碼的解碼器。",
  "choice.appleMedia": "HEVC，直通",
  "choice.appleMedia.note":
    "Mac 自己的 4:4:4 畫面。建議使用，畫質最好。Safari 可能以減半的色彩（4:2:0）顯示；桌面版 Chrome 和 Edge 能解碼這個 HEVC 時會保留完整色彩。",
  "choice.appleH264": "H.264（beta），直通",
  "choice.appleH264.note":
    "Mac 自己的 4:2:0 畫面，由瀏覽器自己的解碼器解碼。用於相容性。",
  "choice.appleH264.none": "這個瀏覽器沒有能解碼 Mac H.264 的視訊解碼器。",
  "choice.appleAdaptive": "Apple 的 Adaptive，直通",
  "choice.appleAdaptive.note":
    "Mac 自己的 Adaptive 品質，與 Apple 檢視器相同：先粗略繪製再精修，在任何連線上都一樣，連線較慢時更新較少。由這個頁面解碼，一律有損。",
  "choice.wlshareVideo": "視訊",
  "choice.wlshareVideo.note":
    "wlshare 對整個桌面的 H.264，配合這個瀏覽器的連線：連線較慢時畫面先變粗，再減少影格，桌面靜止後畫面會精修。主機處理器負擔較輕，主機有硬體編碼器時由其編碼，但文字可能沒那麼清晰。適用於任何連線；一律有損。",
  "choice.wlshareVideo.none":
    "這個瀏覽器沒有能解碼 wlshare 視訊 H.264 的視訊解碼器。",
  "choice.wlshare444": "視訊 4:4:4（alpha）",
  "choice.wlshare444.note":
    "wlshare 的 4:4:4 視訊，每個像素都有色彩取樣，和視訊一樣配合這個瀏覽器的連線：連線較慢時畫面先變粗，再減少影格，桌面靜止後畫面會精修。文字比視訊清晰。wlshare 的編碼代理程式執行於 Mac 上、且這個瀏覽器能解碼 4:4:4 的 HEVC（原生或在這個頁面中）時，編碼為一道 HEVC 串流，由 Mac 的硬體編碼，由一個解碼器解碼；若瀏覽器的解碼器會把 HEVC 的色彩減半（Safari 可能如此），則改為收到 H.264。否則編碼為三道 H.264 串流，畫面的每個平面各一道，主機有硬體 H.264 編碼器時由它編碼，否則使用 libx264；只有黑白變化時只傳送亮度那一道；由這個瀏覽器的三個視訊解碼器解碼，再以 WebGL 2 合成。一律有損。",
  "choice.wlshare444.none":
    "這個瀏覽器無法顯示 wlshare 的 4:4:4 視訊：這需要能解碼其 H.264 的視訊解碼器，以及 WebGL 2。",
  "choice.wlshareMotion": "逐步無損",
  "choice.wlshareMotion.note":
    "wlshare 自己的圖塊：桌面靜止處為無損 WebP，只有移動處為 H.264（主機有硬體編碼器時由其編碼，否則使用 libx264），停止後再次無損。最終畫面無損，但位元組數是視訊的好幾倍：建議使用 Wi-Fi 或更好的連線，不建議在手機或平板上使用。",
  "choice.wlshareMotion.none":
    "這個瀏覽器沒有能解碼 wlshare 移動區域 H.264 的視訊解碼器。",
  "choice.wlshareLossless": "完全無損（實驗性）",
  "choice.wlshareLossless.note":
    "wlshare 的圖塊，無論靜止或移動，每個圖塊都完全精確，不使用視訊：靜止部分使用 RDP 的平面編解碼器，與 Windows 主機在 Lossless 原則下的繪製方式相同；移動部分以中位數預測器編碼，連線較慢時影格減少。位元組數是視訊的許多倍：建議使用有線連線，不建議在手機或平板上使用。由這個頁面解碼，不需要視訊解碼器。",
  "choice.kind.adaptive": "自適應",
  "choice.kind.adaptive.note":
    "配合這個瀏覽器的連線，連線較慢時畫面先變粗，再減少影格：wlshare 的視訊（4:2:0 或 4:4:4）。一律有損。",
  "choice.kind.lossless": "無損（需要高頻寬）",
  "choice.kind.lossless.note":
    "桌面靜止後即精確，或全程精確，位元組數是自適應畫面的許多倍。逐步無損的畫面建議使用 Wi-Fi 或更好的連線，完全無損的畫面建議使用有線連線；不建議在手機或平板上使用。",
  "choice.noteSeparator": "",
  "choice.appleFull": "Full 品質，無損（beta）",
  "choice.appleFull.note":
    "Mac 的無損 Full 品質，以無損 PNG 圖塊傳送到這個瀏覽器：每處變化立即精確，連線較慢時更新較少。位元組數是 Adaptive 畫面的許多倍：不建議在低頻寬連線或行動裝置上使用，也不建議用於大面積畫面頻繁變化的高動態內容，例如影片。這個瀏覽器回來後會繼續。",
  "choice.gatewayTiles": "無損圖塊",
  "choice.gatewayTiles.note":
    "閘道以無損 PNG 圖塊傳送這個桌面：每處變化立即精確，連線較慢時更新較少。不建議在低頻寬連線或行動裝置上使用，也不建議用於大面積畫面頻繁變化的高動態內容，例如影片。",
  "choice.size.window": "這個視窗的大小",
  "choice.size.window.note": "桌面會隨視窗的變化而調整。",
  "choice.size.screen": "這個螢幕的大小",
  "choice.size.screen.note": "只在橫向時要求一次，旋轉不會改變它。",
  "choice.size.remote": "遠端自己的大小",
  "choice.size.remote.note": "這個目標以其伺服器的大小顯示。",
  "choice.size.points": "{w}×{h}",
  "choice.size.default": "{w}×{h}（預設）",
  "choice.size.configured.note": "為這個目標設定的大小，桌面會維持這個大小。",
  "choice.size.default.note": "預設大小，桌面會維持這個大小。",
  "choice.sound": "聲音",
  "choice.sound.note": "取得遠端的聲音並在這裡播放。",
  "choice.sound.noDecoder":
    "這個瀏覽器沒有可用來播放的 WebCodecs AudioDecoder。",
  "choice.sound.opus.note": "壓縮音訊，最高 192 kbit/s，連線跟不上時會降低。",
  "choice.sound.flac.note": "無損，音樂約每秒 1 百萬位元。適用於區域網路。",
  "choice.sound.flac.none": "這個瀏覽器的 AudioDecoder 無法解碼 FLAC。",
  "choice.camera": "攝影機（實驗性）",
  "choice.camera.note":
    "在工作階段期間提供遠端一台 H.264 攝影機。遠端有應用程式使用攝影機時，這個瀏覽器的攝影機才會開啟。適用於通話。",
  "choice.microphone": "麥克風（實驗性）",
  "choice.microphone.note":
    "在工作階段期間提供遠端一支麥克風，以語音 Opus 傳送。遠端有應用程式錄音時，這個瀏覽器的麥克風才會開啟。適用於通話或錄音。",
  "choice.view.one": "一次一個（beta）",
  "choice.view.one.note":
    "先顯示主螢幕，其他螢幕在顯示器選單中，使用下方選擇的畫面。",
  "choice.view.combined": "合併顯示（alpha）",
  "choice.view.combined.note":
    "同時顯示所有螢幕，就像 Apple 檢視器的 Combined Display，使用下方選擇的畫面。最適合能放進一個視窗的兩個螢幕。",
  "choice.placement.right": "右側",
  "choice.placement.left": "左側",
  "choice.placement.top": "上方",
  "choice.placement.bottom": "下方",
  "choice.pipeline.noDecoder":
    "這個瀏覽器沒有能解碼主機 H.264 的 VideoDecoder。",
  "choice.pipeline.highQuality": "高品質",
  "choice.pipeline.highQuality.note":
    "管線中 H.264 以外的編解碼器，由這個頁面合成。依影格速率自動調整：連線較慢時影格減少，但畫面不會變粗。主機原則為 Lossless 時完全精確，否則大部分一開始就是完整品質，其餘部分在靜止後片刻內變清晰。",
  "choice.pipeline.desktop": "H.264 全螢幕（beta）",
  "choice.pipeline.desktop.note":
    "整個桌面以 H.264 傳送，由主機配合連線，由這個瀏覽器自己的視訊解碼器播放，頁面中不合成圖形管線：三者中記憶體和處理器用量最少。主機在 GPU 上編碼 H.264 時為全色度（4:4:4），其兩幅畫面由這個頁面以 WebGL 2 還原。建議在手機或平板上使用。",
  "choice.pipeline.region": "H.264 區域（alpha）",
  "choice.pipeline.region.note":
    "桌面像視訊一樣移動的地方使用 H.264，其他地方使用管線的其他編解碼器，兩者都配合連線：H.264 依位元速率調整，其餘部分在連線跟不上時先變粗。由這個頁面搭配視訊解碼器合成，三者中記憶體用量最多：不建議在手機或平板上使用。",

  // TargetPicker.tsx: the target picker.
  "common.reload": "重新載入",
  "common.connecting": "正在連線…",
  "picker.loadFailed": "無法載入目標",
  "picker.backToTargets": "回到目標",
  "picker.heading": "選擇目標",
  "picker.loading": "正在載入目標…",
  "picker.none": "尚未設定任何目標。",
  "picker.size": "大小",
  "picker.secondDisplay": "第二個顯示器",
  "picker.passthrough": "直通",
  "picker.start": "開始",
  "picker.displays": "顯示器",
  "picker.picture": "畫面",
  "picker.soundFormat": "聲音格式",
  "picker.graphics": "圖形",
  "picker.about": "關於「{option}」",

  // throughput.ts: the throughput view's ranges, units and errors.
  "throughput.socket.session": "工作階段",
  "throughput.socket.audio": "音訊",
  "throughput.socket.camera": "攝影機",
  "throughput.socket.mic": "麥克風",
  "throughput.unit.seconds": "秒",
  "throughput.unit.minutes": "分鐘",
  "throughput.unit.hours": "小時",
  "throughput.unit.days": "天",
  "throughput.range.all": "所有保留的紀錄",
  "throughput.range.last.seconds_one": "過去 {amount} 秒",
  "throughput.range.last.seconds_other": "過去 {amount} 秒",
  "throughput.range.last.minutes_one": "過去 {amount} 分鐘",
  "throughput.range.last.minutes_other": "過去 {amount} 分鐘",
  "throughput.range.last.hours_one": "過去 {amount} 小時",
  "throughput.range.last.hours_other": "過去 {amount} 小時",
  "throughput.range.last.days_one": "過去 {amount} 天",
  "throughput.range.last.days_other": "過去 {amount} 天",
  "throughput.notRecording": "這個閘道沒有記錄傳輸量",
  "throughput.loadFailedStatus": "無法載入傳輸量（HTTP {status}）",
  "throughput.loadFailed": "無法載入傳輸量",
  "throughput.span.seconds": "{n} 秒",
  "throughput.span.minutes": "{n} 分鐘",
  "throughput.span.hours": "{n} 小時",
  "throughput.span.days": "{n} 天",
  "throughput.noTarget": "無目標（選擇器）",

  // ThroughputPanel.tsx: the throughput view.
  "throughput.title": "傳輸量",
  "throughput.hint":
    "這個瀏覽器與閘道之間的速率，依目標和 WebSocket 區分，單位為每秒位元數，由閘道每秒取樣一次。",
  "throughput.tileSub": "平均 {mean}，尖峰 {peak}，{range}",
  "throughput.now": "現在",
  "throughput.secondsAgo": "{secs} 秒前",
  "throughput.spanAgo": "{span}前",
  "throughput.scale": "刻度：0 – {top}",
  "throughput.scaleAveraged": "每 {step}平均 · 刻度：0 – {top}",
  "throughput.chartLabel": "{name}，{range}，平均 {mean}，尖峰 {peak}",
  "throughput.notRead": "未讀取",
  "throughput.rateNow": "目前速率",
  "throughput.toBrowser": "傳往瀏覽器",
  "throughput.fromBrowser": "來自瀏覽器",
  "throughput.apply": "套用",
  "throughput.timeRange": "時間範圍",
  "throughput.custom": "自訂…",
  "throughput.between": "時段…",
  "throughput.last": "過去",
  "throughput.amount": "數量",
  "throughput.unit": "單位",
  "throughput.from": "從",
  "throughput.to": "到",
  "throughput.start": "開始時間",
  "throughput.end": "結束時間",
  "throughput.target": "目標",
  "throughput.allTargets": "所有目標",
  "throughput.socket": "通訊端",
  "throughput.allSockets": "所有通訊端",
  "throughput.resume": "繼續",
  "throughput.pause": "暫停",

  // ClipboardPanel.tsx: the clipboard panel.
  "clipboard.close": "關閉剪貼簿",
  "clipboard.meta.unknown": "未知",
  "clipboard.meta.length": "長度 {bytes}B",
  "clipboard.meta.limit": "上限 {bytes}B",
  "clipboard.meta.at": "時間 {at}",
  "clipboard.nothingToCopy": "沒有可複製的內容",
  "clipboard.tooLargeNotice": "遠端剪貼簿太大，無法傳輸",
  "clipboard.enterFirst": "請先顯示或輸入剪貼簿文字",
  "clipboard.sent": "剪貼簿已傳送到遠端",
  "clipboard.sentUnconfirmed": "已傳送，但這部伺服器可能會忽略",
  "clipboard.sending": "正在傳送…",
  "clipboard.sentNoConfirm": "已傳送。遠端不會確認是否收到",
  "clipboard.sendRefused": "遠端沒有接受剪貼簿",
  "clipboard.sendNoAnswer": "遠端沒有回應，可能沒有收到剪貼簿",
  "clipboard.copied": "剪貼簿已複製",
  "clipboard.copyRefused": "這個瀏覽器拒絕了複製",
  "clipboard.tooLargeLabel": "遠端剪貼簿太大；改為輸入",
  "clipboard.tooLarge": "太大，無法傳輸。請在遠端少複製一些，或按一下後輸入",
  "clipboard.revealLabel": "顯示遠端剪貼簿內容",
  "clipboard.reveal": "按一下任意處即可顯示",
  "clipboard.text": "剪貼簿文字",
  "clipboard.tooLong": "太長：{bytes} 位元組，上限為 {limit}",
  "clipboard.send": "傳送",
  "clipboard.copy": "複製",
  "clipboard.unconfirmed": "這部伺服器沒有宣告剪貼簿，文字可能無法傳輸。",
  "clipboard.count": "{bytes} / {limit} 位元組",

  // SoftKeyboardPanel.tsx: the soft keyboard. Key caps are keys' names and stay as they are.
  "keyboard.left": "左",
  "keyboard.up": "上",
  "keyboard.down": "下",
  "keyboard.right": "右",
  "keyboard.sticky": "相黏",
  "keyboard.stickyModifiers": "相黏輔助按鍵",
  "keyboard.drag": "拖曳螢幕鍵盤",
  "keyboard.close": "關閉螢幕鍵盤",

  // floatingButton.tsx: the menu's button.
  "menu.button.title": "{shortcut} 可隱藏這個按鈕",
  "menu.button.open": "開啟選單",
  "menu.button.close": "關閉選單",

  // RemoteDesktop.tsx: the session's status, its notices over the desktop, and its banner.
  "status.connected": "正在連線到遠端桌面…",
  "status.reconnecting": "正在重新連線…",
  "status.busy": "工作階段使用中",
  "status.takenOver": "工作階段已被接管",
  "status.failed": "無法開啟工作階段",
  "status.unavailable": "無法使用顯示器",
  "status.idle": "未連線",
  "status.stale": "頁面已過期",
  "status.display.takenOver": "顯示器已被接管",
  "status.display.busy": "顯示器使用中",
  "status.busy.hint": "這個桌面已在另一個瀏覽器中開啟。",
  "status.display.busy.hint":
    "顯示器 {display} 已在另一個分頁中開啟，一次只能在一個分頁中顯示。",
  "status.takeOver": "接管",
  "status.retry": "重試",
  "status.idle.hint":
    "顯示器 {display} 沒有在這個分頁中顯示。連線後即可在這裡顯示。",
  "status.connect": "連線",
  "status.takenOver.hint": "另一個瀏覽器接管了這個工作階段。",
  "status.display.takenOver.hint": "另一個分頁接管了顯示器 {display}。",
  "status.takeBack": "取回",
  "status.oversize": "太大，無法顯示",
  "status.oversize.why":
    "遠端傳送的遠端桌面為 {w}×{h} 像素，超過其視訊串流能承載的 3840×2400。",
  "status.oversize.choose": "選擇一個顯示器單獨顯示：",
  "status.oversize.wait": "在遠端桌面變小之前，無法顯示任何內容。",
  "status.notResponding.remote": "遠端沒有回應",
  "status.notResponding.gateway": "閘道沒有回應",
  "status.notResponding.hint": "恢復回應前，輸入會先暫停傳送。",
  "status.pageAway": "工作階段所在的分頁已關閉或中斷連線",
  "status.pageAway.hint": "該分頁離開滿一分鐘後若仍未恢復，工作階段就會結束。",
  "status.resizing": "正在調整大小…",
  "status.screenUnavailable": "無法使用螢幕",
  "status.screenUnavailable.hint":
    "正在等待 Mac 的畫面。畫面恢復前，輸入會先暫停傳送。",
  "status.withheld": "這個大小沒有畫面",
  "status.withheld.anySized":
    "Mac 不傳送 {w}×{h} 顯示器的畫面。請調整視窗大小，試試其他大小。",
  "status.withheld.any":
    "Mac 不傳送這個大小的顯示器畫面。請調整視窗大小，試試其他大小。",
  "status.withheld.hevcSized":
    "Mac 不傳送 {w}×{h} 顯示器的 H.264 畫面。請調整視窗大小，試試其他大小，或以 HEVC 開始工作階段。",
  "status.withheld.hevc":
    "Mac 不傳送這個大小的顯示器 H.264 畫面。請調整視窗大小，試試其他大小，或以 HEVC 開始工作階段。",
  "video.outOfMemory.newTab":
    "這個頁面記憶體不足，而在這部裝置上重新載入無法釋放記憶體。請關閉這個分頁，並在新分頁中開啟這個頁面，重新開始工作階段。",
  "video.outOfMemory.reload":
    "這個頁面記憶體不足。重新載入即可釋放記憶體；工作階段會保持連線並恢復。",

  // framePainter.ts and videoDecoder.ts: why the picture stopped, in the banner over the desktop.
  "video.reconnect": "請重新載入頁面以重新連線。",
  "video.composeFailed":
    "這個瀏覽器無法合成主機的圖形（{why}）。開始前在「圖形」下選擇 H.264 全螢幕，會以視訊播放，不在這裡合成，需要的記憶體也較少。{reconnect}",
  "video.standardFailed": "這個瀏覽器無法解碼 Mac 的畫面（{why}）。{reconnect}",
  "video.presentFailed": "這個瀏覽器無法呈現解碼後的畫面（{why}）。{reconnect}",
  "video.compositorFailed": "這個瀏覽器無法載入圖形合成器（{why}）。",
  "video.displayFailed": "這個瀏覽器無法顯示顯示器 {display} 的畫面（{why}）。",
  "video.displayEnded":
    "這個瀏覽器無法顯示顯示器 {display} 的畫面（{why}）。{reconnect}",
  "video.mirrorEnded":
    "這個瀏覽器無法顯示這個顯示器的畫面（{why}）。{reconnect}",
  "video.refused.hevc": "Mac 的 HEVC",
  "video.noOwnDecoder":
    "這個瀏覽器自己的解碼器不支援 {what}，而這個頁面也無法執行自己的解碼器：這需要 WebGL 2 和跨來源隔離的頁面。",
  "video.noDecoder": "這個瀏覽器無法解碼視訊。",
  "video.refused": "這個瀏覽器無法解碼這個目標傳送的視訊（{decode}）。",
  "video.decoderFailed": "這個瀏覽器的視訊解碼器發生錯誤（{why}）。",
  "video.frameRefused": "這個瀏覽器的視訊解碼器拒絕了一個影格（{why}）。",

  // useRemoteDesktop.ts: why a session, a display's tab or a device did not start.
  "session.noAnswer": "伺服器沒有回應",
  "session.answered": "伺服器回應了 {status}",
  "session.unreadable": "無法讀取伺服器的回應",
  "session.noCamera": "這個瀏覽器無法提供攝影機",
  "session.noMicrophone": "這個瀏覽器無法提供麥克風",
  "session.noAudio": "這個瀏覽器無法播放遠端音訊",
  "session.tab.noSession":
    "這個瀏覽器沒有開啟中的工作階段。請先在另一個分頁中開始一個。",
  "session.tab.notShown":
    "只有在提供「所有顯示器」的目標上，並在工作階段的顯示器選單中選取它時，顯示器 {display} 才會在這裡顯示。",

  // gatewayVersion.ts: a page that outlived its gateway.
  "version.unstated":
    "這個頁面的版本是 v{page}，而閘道沒有表明其版本。請重新載入頁面。",
  "version.mismatch":
    "這個頁面的版本是 v{page}，而閘道是 v{gateway}。請重新載入頁面。",

  // cameraSender.ts: why the camera offered to the remote is not working, in the Info card.
  "camera.notAllowed": "這個瀏覽器未獲准使用攝影機；請在網站設定中允許",
  "camera.none": "這個瀏覽器沒有可提供的攝影機",
  "camera.busy": "無法開啟攝影機；可能有其他應用程式正在使用",
  "camera.notOpened": "無法開啟攝影機",
  "camera.noTrack": "攝影機沒有產生視訊軌",
  "camera.noEncoder": "這個瀏覽器沒有 VideoEncoder",
  "camera.noProcessor":
    "這個瀏覽器無法讀取攝影機畫面（沒有 MediaStreamTrackProcessor）",
  "camera.noCapture": "這個瀏覽器不提供攝影機擷取",
  "camera.cannotEncode": "這個瀏覽器無法以 {width}x{height} 編碼 {codec}",
  "camera.notEncoded": "無法編碼攝影機畫面",
  "camera.captureFailed": "攝影機擷取失敗",
  "camera.stopped": "攝影機已停止",
  "camera.notCarried": "這個目標不支援攝影機",

  // micSender.ts: the same, for the microphone.
  "mic.notAllowed": "這個瀏覽器未獲准使用麥克風；請在網站設定中允許",
  "mic.none": "這個瀏覽器沒有可提供的麥克風",
  "mic.busy": "無法開啟麥克風；可能有其他應用程式正在使用",
  "mic.notOpened": "無法開啟麥克風",
  "mic.noTrack": "麥克風沒有產生音訊軌",
  "mic.noEncoder": "這個瀏覽器沒有 AudioEncoder",
  "mic.noProcessor":
    "這個瀏覽器無法讀取麥克風音訊（沒有 MediaStreamTrackProcessor）",
  "mic.noCapture": "這個瀏覽器不提供麥克風擷取",
  "mic.cannotEncode": "這個瀏覽器無法將麥克風音訊編碼為 Opus",
  "mic.notEncoded": "無法編碼麥克風音訊",
  "mic.captureFailed": "麥克風擷取失敗",
  "mic.stopped": "麥克風已停止",
  "mic.notCarried": "這個目標不支援麥克風",

  // audioPlayer.ts: why the sound stopped.
  "audio.cannotDecode": "這個瀏覽器無法解碼閘道傳送的 {codec} 音訊。",
  "audio.decoderFailed": "這個瀏覽器的音訊解碼器發生錯誤。",

  // appleMedia.ts: a High Performance Mac's sound this browser cannot play.
  "audio.aacEldUndecoded": "這個瀏覽器無法解碼 Mac 的 AAC-ELD 聲音。",
};
