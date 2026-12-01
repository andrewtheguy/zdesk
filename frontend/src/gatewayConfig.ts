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

let pending: Promise<GatewayConfig> | null = null;

/**
 * The gateway's public config, fetched at most once.
 *
 * Never rejects. A gateway that cannot be reached is a page that is about to fail at
 * something more visible than its branding, so the fallback is the default branding and
 * nothing here handles an error. The language falls back to English with it.
 */
export function gatewayConfig(): Promise<GatewayConfig> {
  pending ??= gatewayFetch("/api/config")
    .then((res) => res.json() as Promise<Partial<GatewayConfig>>)
    .then(parseGatewayConfig)
    .catch(() => FALLBACK);
  return pending;
}
