import { type FormEvent, useState } from "react";
import { AppVersion } from "./AppVersion.tsx";
import { gatewayFetch } from "./gateway.ts";
import { t } from "./i18n/index.ts";

// Too many failed logins, and when to try again: in the seconds `Retry-After`
// names, where it names a number of them.
function tooManyLogins(retryAfter: string | null): string {
  const secs = Number(retryAfter);
  if (retryAfter === null || !Number.isInteger(secs) || secs < 0) {
    return t("login.tooMany");
  }
  return secs === 1
    ? t("login.tooManyIn_one", { secs })
    : t("login.tooManyIn_other", { secs });
}

// The web-login gate: one user, POST /api/auth/login sets the
// session cookie. Shown while the mount-time auth check runs and whenever the
// server answers 401. The version is pinned at the bottom.
export default function Login({
  checking,
  branding,
  onLogin,
}: {
  /** True while the mount-time /api/auth/status probe is still in flight. */
  checking: boolean;
  /** Deployment display name shown as the form heading. */
  branding: string;
  onLogin: () => void;
}) {
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setSubmitting(true);
    setError(null);
    try {
      const res = await gatewayFetch("/api/auth/login", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ username, password }),
      });
      if (res.ok) {
        onLogin();
        return;
      }
      setError(
        res.status === 401
          ? t("login.invalid")
          : res.status === 429
            ? tooManyLogins(res.headers.get("Retry-After"))
            : t("login.failed", { status: res.status }),
      );
    } catch (cause) {
      // What went wrong, not the word "network": `fetch` rejects for a request that
      // never left as well as for one that did, and its own message distinguishes
      // them. "Network error" sent people to check DNS for problems that were not
      // there.
      setError(cause instanceof Error ? cause.message : t("login.unreachable"));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="login-screen">
      {checking ? (
        <span className="login-hint">{t("login.checking")}</span>
      ) : (
        <form className="login-form" onSubmit={(e) => void submit(e)}>
          <h1>{branding}</h1>
          {error && <p className="login-error">{error}</p>}
          <label htmlFor="login-username">{t("login.username")}</label>
          <input
            id="login-username"
            type="text"
            value={username}
            onChange={(e) => setUsername(e.target.value)}
            autoComplete="username"
            autoCapitalize="none"
            autoCorrect="off"
            spellCheck={false}
            disabled={submitting}
          />
          <label htmlFor="login-password">{t("login.password")}</label>
          <input
            id="login-password"
            type="password"
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            autoComplete="current-password"
            disabled={submitting}
          />
          <button type="submit" disabled={submitting}>
            {submitting ? t("login.submitting") : t("login.submit")}
          </button>
        </form>
      )}
      <AppVersion className="login-version" />
    </div>
  );
}
