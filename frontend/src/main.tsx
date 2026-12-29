import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App.tsx";
import "./index.css";
import { chooseAppleMedia } from "./appleMedia.ts";
import { askFlac } from "./flacSound.ts";
import { gatewayConfig } from "./gatewayConfig.ts";
import { askHevcColour } from "./hevcColour.ts";
import { setLanguage } from "./i18n/index.ts";
import { startupPermitted } from "./preflight.ts";
import { chooseRdpH264 } from "./rdpH264.ts";
import { askVideoCodecs } from "./videoCodecs.ts";

const root = document.getElementById("root");
if (!root) {
  throw new Error("Root element not found");
}

// The page's language first, which the gateway's config chooses: everything
// below, the refusal of an insecure page included, is said in it. The config is
// fetched once and shared (gatewayConfig.ts), so `App` reads the same answer, and
// it never rejects: a gateway that cannot be reached leaves the page in English.
setLanguage((await gatewayConfig()).language);

// Before `App`, which asks the gateway who this is on its first render: a session
// claimed from a page without a secure context is a session taken away from
// wherever it was working. See preflight.ts. Then the questions asked of the
// browser's decoders, each a no where it has none — whether it has a video
// decoder for H.264, a High Performance Mac's and wlshare's, which the picker
// greys by (videoCodecs.ts), and lossless sound (flacSound.ts); a High
// Performance Mac's HEVC and the H.264 of an RDP host's pipeline, whose answers
// every session socket this page opens carries (appleMedia.ts, rdpH264.ts), and
// whether the browser keeps the colour of HEVC at 4:4:4, which it carries too
// (hevcColour.ts).
// Awaited here so that nothing downstream has to wait on it or carry a path for its
// absence.
if (startupPermitted(root)) {
  await Promise.all([
    chooseAppleMedia(),
    chooseRdpH264(),
    askVideoCodecs(),
    askFlac(),
    askHevcColour(),
  ]);
  createRoot(root).render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
}
