import { useCallback, useEffect, useRef, useState } from "react";
import { standAlone } from "./displayTab.ts";
import { gatewayFetch, gatewayPath, gatewayUrl } from "./gateway.ts";
import { gatewayConfig } from "./gatewayConfig.ts";
import Instances from "./Instances.tsx";
import { t } from "./i18n/index.ts";
import Login from "./Login.tsx";
import PinLogin from "./PinLogin.tsx";
import { type PinRefusal, refusalText } from "./pinRefusal.ts";
import RemoteDesktop from "./RemoteDesktop.tsx";
import { MUTED_KEY, SESSION_KEY } from "./useRemoteDesktop.ts";

// The display a page at `/display/2` shows in a tab of its own, beside the session
// another tab of this browser holds; null for every other path, which is the page
// that holds the session. Two is the only one: a session lays out two displays at
// most, and the first is the one on the session's own page.
function tabDisplayOf(path: string | null): number | null {
  return path !== null && /^\/display\/2\/?$/.test(path) ? 2 : null;
}

const TAB_DISPLAY = tabDisplayOf(
  gatewayPath(globalThis.location?.pathname ?? "/"),
);

// A display's tab opened from the session's page starts with a copy of that
// page's storage (displayTab.ts). What is the session's goes before anything
// here reads it: the claim, which this page never makes, and the choice of
// sound, which is that page's.
if (TAB_DISPLAY !== null) {
  standAlone([SESSION_KEY, MUTED_KEY]);
}

// Gate the desktop behind the login. The desktop is only mounted once
// authenticated — mounting it claims the session slot, which must not happen
// before the login succeeds.
//
// Which login is the gateway's to say, on /api/auth/status: a served gateway's
// username and password, the proxy in front of it (whose gateway gives the
// browser its login cookie on that request, without asking for anything), or,
// behind the TUI's control plane, the PIN its access panel shows, which the control plane asks for on any of its origins until the
// browser is in. Logged in, its own origin is its landing page, the list of its
// instances, and an instance origin is that instance's gateway.
type Gate =
  | { kind: "checking" }
  | { kind: "password" }
  | { kind: "pin"; problem: string | null }
  | { kind: "instances" }
  | { kind: "desktop" }
  | { kind: "cookieRefused" };

type AuthStatus = {
  authenticated: boolean;
  /**
   * "pin" where the TUI control plane answers, "header" on a gateway whose
   * login is the proxy's in front of it; absent on a password login.
   */
  login?: "pin" | "header";
  /** Where log out goes on a "header" gateway, when its config names one. */
  signOut?: string;
  /** Why no PIN can log anyone in right now, if so. */
  problem?: PinRefusal | null;
};

function gateOf(status: AuthStatus): Gate {
  if (status.login === "header" && !status.authenticated) {
    return { kind: "cookieRefused" };
  }
  if (status.login === "pin") {
    return status.authenticated
      ? { kind: "instances" }
      : { kind: "pin", problem: refusalText(status.problem) };
  }
  return status.authenticated ? { kind: "desktop" } : { kind: "password" };
}

export default function App() {
  const [gate, setGate] = useState<Gate>({ kind: "checking" });
  // Deployment branding (login screen, interstitials, tab title). Defaults to
  // "zDesk" and stays there until GET /api/config answers — a public route,
  // so it resolves before login.
  const [branding, setBranding] = useState("zDesk");

  useEffect(() => {
    let cancelled = false;
    gatewayConfig().then(({ branding, logo }) => {
      if (cancelled) {
        return;
      }
      if (branding) {
        setBranding(branding);
        document.title = branding;
      }
      // The tab's icon. There is no <link rel="icon"> in index.html to fight
      // with — a gateway without a logo keeps no icon at all — so this only ever
      // adds one, and never needs removing: the config is fetched once per page.
      if (logo) {
        const link = document.createElement("link");
        link.rel = "icon";
        link.href = gatewayUrl("/api/logo");
        document.head.appendChild(link);
      }
    });
    return () => {
      cancelled = true;
    };
  }, []);

  // Asked on load, and again whenever the answer may have changed: after a
  // logout, and on a 401 mid-session, when a restart wiped the in-memory
  // logins. Behind the TUI that is the control plane answering where the
  // instance's gateway had been, and the PIN is entered here, in place.
  const signOut = useRef<string | null>(null);
  const check = useCallback(() => {
    setGate({ kind: "checking" });
    const ask = () =>
      gatewayFetch("/api/auth/status").then(
        (res) => res.json() as Promise<AuthStatus>,
      );
    ask()
      // Where the login is the proxy's, the first answer without a login
      // carries the cookie that is one, so it is asked once more. A browser
      // that did not keep the cookie is told no again and stops there, rather
      // than going round between this and the desktop's 401 for ever.
      .then((status) =>
        status.login === "header" && !status.authenticated ? ask() : status,
      )
      .then((status) => {
        signOut.current = status.signOut ?? null;
        setGate(gateOf(status));
      })
      .catch(() => setGate({ kind: "password" }));
  }, []);

  useEffect(check, [check]);

  // Log out: end this browser's login. The slot token goes too, so
  // the next login claims fresh instead of silently reattaching. Where the
  // login is the proxy's, the page then goes to the proxy's sign-out, which ends
  // the login that would otherwise let it straight back in.
  const logout = useCallback(() => {
    sessionStorage.removeItem(SESSION_KEY);
    void gatewayFetch("/api/auth/logout", { method: "POST" }).finally(() => {
      if (signOut.current !== null) {
        window.location.assign(signOut.current);
      } else {
        check();
      }
    });
  }, [check]);

  switch (gate.kind) {
    case "checking":
    case "password":
      return (
        <Login
          checking={gate.kind === "checking"}
          branding={branding}
          onLogin={() => setGate({ kind: "desktop" })}
        />
      );
    case "pin":
      return <PinLogin branding={branding} problem={gate.problem} />;
    case "instances":
      return <Instances onUnauthorized={check} />;
    case "cookieRefused":
      return (
        <div className="login-screen">
          <p className="login-error">{t("login.cookieRefused")}</p>
        </div>
      );
  }
  return (
    <RemoteDesktop
      branding={branding}
      tabDisplay={TAB_DISPLAY}
      onLogout={logout}
      onUnauthorized={check}
    />
  );
}
