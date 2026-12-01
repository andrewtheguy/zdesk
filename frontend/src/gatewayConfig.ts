// `GET /api/config`, fetched once per page and shared.
//
// A public route, so it resolves before authentication — which is what lets `App` put the
// deployment's branding on the login screen. A module-level promise keeps it one request
// however many callers there turn out to be.

import { gatewayFetch } from "./gateway.ts";
import { isLanguage, type Language } from "./i18n/index.ts";

export interface GatewayConfig {
  branding: string;
  /** Whether the gateway serves an icon at `/api/logo`. */
  logo: boolean;
  /** Whether the gateway records throughput `GET /api/throughput` can read. */
  throughput: boolean;
  /** The page's language, `[server].language`: the gateway's to choose, not the browser's. */
  language: Language;
}

const FALLBACK: GatewayConfig = {
  branding: "zDesk",
  logo: false,
  throughput: false,
  language: "en",
};

/** The config in a response body, holding each key to its type and its fallback. */
export function parseGatewayConfig(
  config: Partial<GatewayConfig>,
): GatewayConfig {
  return {
    branding: config.branding || FALLBACK.branding,
    logo: config.logo === true,
    throughput: config.throughput === true,
    // One this build does not know is English, as is a gateway that names none.
    language: isLanguage(config.language) ? config.language : FALLBACK.language,
  };
}

// How long the page waits for its config. The page is drawn only once its language
// is known (main.tsx), so a request that hangs, behind a stalled proxy say, would
// leave it blank; past this it is drawn with the fallback, as for a gateway that
// cannot be reached.
const CONFIG_WAIT_MS = 5000;

let pending: Promise<GatewayConfig> | null = null;

/**
 * The gateway's public config, fetched at most once.
 *
 * Never rejects. A gateway that cannot be reached, or does not answer within
 * `CONFIG_WAIT_MS`, is a page that is about to fail at something more visible than
 * its branding, so the fallback is the default branding and nothing here handles an
 * error. The language falls back to English with it.
 */
export function gatewayConfig(): Promise<GatewayConfig> {
  if (pending === null) {
    // A browser without `AbortSignal.timeout` (Safari before 16) waits as long
    // as the request takes: calling it there would throw before the catch below.
    const signal =
      typeof AbortSignal.timeout === "function"
        ? AbortSignal.timeout(CONFIG_WAIT_MS)
        : undefined;
    pending = gatewayFetch("/api/config", { signal })
      .then((res) => res.json() as Promise<Partial<GatewayConfig>>)
      .then(parseGatewayConfig)
      .catch(() => FALLBACK);
  }
  return pending;
}
