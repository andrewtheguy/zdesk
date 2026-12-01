import { useEffect, useState } from "react";
import { AppVersion } from "./AppVersion.tsx";
import { gatewayFetch } from "./gateway.ts";
import { type PlainKey, t } from "./i18n/index.ts";

// The TUI control plane's landing page: its instances, a running one as a link
// to the instance's own origin, which this browser's login reaches too. Started
// and stopped in the TUI, so the list is asked again every two seconds.
type Instance = {
  name: string;
  state: string;
  /** The instance's own origin; null while it is not running. */
  open: string | null;
};

const REFRESH_MS = 2000;

/** The control plane's instances, or null when this browser is not logged in. */
async function fetchInstances(): Promise<Instance[] | null> {
  const res = await gatewayFetch("/api/instances");
  if (res.status === 401) {
    return null;
  }
  if (!res.ok) {
    throw new Error(t("instances.answered", { status: res.status }));
  }
  return (await res.json()) as Instance[];
}

// An instance's state as the TUI names it on the wire (src/worker/manager.rs),
// in this page's words; one this build does not know is shown as sent.
const STATES = {
  stopped: "instances.state.stopped",
  starting: "instances.state.starting",
  running: "instances.state.running",
  exited: "instances.state.exited",
  failed: "instances.state.failed",
} as const satisfies Record<string, PlainKey>;

function stateLabel(state: string): string {
  return state in STATES ? t(STATES[state as keyof typeof STATES]) : state;
}

export default function Instances({
  onUnauthorized,
}: {
  onUnauthorized: () => void;
}) {
  const [instances, setInstances] = useState<Instance[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    const load = () =>
      fetchInstances().then(
        (list) => {
          if (cancelled) {
            return;
          }
          if (list === null) {
            onUnauthorized();
            return;
          }
          setInstances(list);
          setError(null);
        },
        (cause: unknown) => {
          if (!cancelled) {
            setError(cause instanceof Error ? cause.message : String(cause));
          }
        },
      );
    void load();
    const timer = setInterval(() => void load(), REFRESH_MS);
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
  }, [onUnauthorized]);

  return (
    <div className="login-screen">
      <div className="instances">
        <h1>{t("instances.heading")}</h1>
        <p className="login-hint">{t("instances.hint")}</p>
        {error && (
          <p className="login-error" role="alert">
            {error}
          </p>
        )}
        {instances?.length === 0 && (
          <p className="login-hint">
            {t("instances.noneBefore")}
            <kbd>n</kbd>
            {t("instances.noneAfter")}
          </p>
        )}
        <ul className="instances-list">
          {instances?.map((instance) => (
            <li key={instance.name}>
              {instance.open ? (
                <a href={instance.open}>{instance.name}</a>
              ) : (
                <span className="instances-name">{instance.name}</span>
              )}
              <span className={`instances-state is-${instance.state}`}>
                {stateLabel(instance.state)}
              </span>
            </li>
          ))}
        </ul>
      </div>
      <AppVersion className="login-version" />
    </div>
  );
}
