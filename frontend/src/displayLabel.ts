import { t } from "./i18n/index.ts";
import type { DisplayInfo } from "./protocol.ts";

/** What the display menu and panel call `display`, in the page's language. */
export function displayLabel(display: Pick<DisplayInfo, "label">): string {
  const label = display.label;
  switch (label.kind) {
    case "number":
      return t("display.numbered", { display: label.number });
    case "virtual":
      return t("display.label.virtual");
    case "output":
      return label.name;
    case "all":
      return t("display.label.all");
  }
}

/** The line under `display`'s label, in the page's language. */
export function displayDetail(display: Pick<DisplayInfo, "detail">): string {
  const detail = display.detail;
  switch (detail.kind) {
    case "size":
      return detail.scale === null
        ? t("display.detail.size", {
            width: detail.width,
            height: detail.height,
          })
        : t("display.detail.scaled", {
            width: detail.width,
            height: detail.height,
            scale: detail.scale,
          });
    case "tabs":
      return t("display.detail.tabs");
    case "none":
      return "";
  }
}
