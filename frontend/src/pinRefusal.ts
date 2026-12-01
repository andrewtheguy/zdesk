import { t } from "./i18n";

/**
 * Why the TUI's control plane refused a PIN, or why no PIN can log anyone in
 * now: what `/api/auth/status` says as `problem` and a refused `/api/auth/pin`
 * as `refusal` (src/worker/access.rs, `Refusal::to_json`). The page writes the
 * sentence, so it is in the page's language.
 */
export type PinRefusal =
  | { kind: "six_digits" }
  | { kind: "wrong"; left: number }
  | { kind: "used" }
  | { kind: "withdrawn"; after: number }
  | { kind: "expired" };

/** The refusal as the PIN form says it; `null` for one this page cannot read. */
export function refusalText(refusal: unknown): string | null {
  if (typeof refusal !== "object" || refusal === null) {
    return null;
  }
  const r = refusal as Record<string, unknown>;
  switch (r.kind) {
    case "six_digits":
      return t("pin.refusal.sixDigits");
    case "wrong": {
      const left = Number(r.left);
      return left === 1
        ? t("pin.refusal.wrong_one", { left })
        : t("pin.refusal.wrong_other", { left });
    }
    case "used":
      return t("pin.refusal.used");
    case "withdrawn":
      return t("pin.refusal.withdrawn", { after: Number(r.after) });
    case "expired":
      return t("pin.refusal.expired");
    default:
      return null;
  }
}
