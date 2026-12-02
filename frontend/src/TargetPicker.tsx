import { Fragment, useEffect, useId, useRef, useState } from "react";
import { AppVersion } from "./AppVersion.tsx";
import { decodesAppleMedia } from "./appleMedia.ts";
import { connectionShortLabel } from "./connectionLabel.ts";
import { decodesFlac } from "./flacSound.ts";
import { gatewayFetch } from "./gateway.ts";
import { versionMismatch } from "./gatewayVersion.ts";
import { t } from "./i18n/index.ts";
import { decodesAudio } from "./preflight.ts";
import { composesRdpGraphics } from "./rdpGraphics.ts";
import { decodesRdpH264 } from "./rdpH264.ts";
import { runnableDecoders } from "./softwareSupport.ts";
import ThroughputPanel, { useThroughputAvailable } from "./ThroughputPanel.tsx";
import {
  type Choices,
  type DeviceRow,
  type PictureKind,
  type PictureOption,
  type Pipeline,
  type PipelineOption,
  readRememberedChoices,
  rememberChoice,
  type Sound,
  type SoundRow,
  type TargetInfo,
  targetOptions,
  type ViewOption,
} from "./targetChoices.ts";
import { sizeFollows } from "./useRemoteDesktop.ts";
import {
  decodesAppleH264,
  decodesRdpVideo,
  decodesWlshareH264,
  decodesWlshareVp9,
} from "./videoCodecs.ts";
import { presentsPlanesView } from "./wlsharePlanes.ts";

// The post-login target picker: the state where the user is authenticated and
// holds the session slot, but no connection has started yet (see
// useRemoteDesktop's "picker" mode). It lists the `[[targets]]` profiles from
// GET /api/targets. Picking one opens it rather than connecting: what the
// session is started with — its size, sound, a passthrough — is chosen under it,
// and Start is what connects (targetChoices.ts has the rules for which options
// a target shows and which are greyed). The size the desktop will have is shown
// there before Start, as a choice where there are two. Every target starts
// closed, a gateway's only one included, so starting a session is the same two
// steps everywhere.
//
// `connect` sends the Start over the live socket with the choices; `sound` tells
// it the session will carry the remote's sound, so the click is spent on an audio
// context. `pendingTarget` is the profile a Start is waiting on (buttons lock
// until the server answers). `connectError` carries a failed connect's message so
// it shows here rather than on a dead-end screen, until the picker moves to
// another screen: opening or closing a target, or the throughput view, calls
// `dismissConnectError`, so the message is never read against a target it is not
// about. `onLogout` ends the web login;
// `onUnauthorized` fires if the target list itself comes back 401 (the login
// expired).

export default function TargetPicker({
  branding,
  connect,
  pendingTarget,
  connectError,
  dismissConnectError,
  onLogout,
  onUnauthorized,
}: {
  branding: string;
  connect: (name: string, choices: Choices, sound: boolean) => void;
  pendingTarget: string | null;
  connectError: string | null;
  dismissConnectError: () => void;
  onLogout: () => void;
  onUnauthorized: () => void;
}) {
  const [targets, setTargets] = useState<TargetInfo[] | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  // Set when the list came from a gateway of another version than this page's
  // (gatewayVersion.ts): what to say, beside a Reload.
  const [stale, setStale] = useState<string | null>(null);
  // The one target whose options are showing, by name.
  const [openTarget, setOpenTarget] = useState<string | null>(null);
  // What was chosen under each target the last time, in this browser. It
  // replaces the one sound checkbox the picker used to have: the choice is each
  // target's, and it is made where the target is.
  const [remembered, setRemembered] = useState(readRememberedChoices);
  // Offered only on a gateway with `[meter].enabled`; the view replaces the list while open.
  const throughputAvailable = useThroughputAvailable();
  const [showThroughput, setShowThroughput] = useState(false);
  // Every change of screen goes through here, which takes the last failure's
  // message down with it.
  const showScreen = (target: string | null, throughput: boolean) => {
    dismissConnectError();
    setOpenTarget(target);
    setShowThroughput(throughput);
  };

  useEffect(() => {
    let cancelled = false;
    gatewayFetch("/api/targets")
      .then((res) => {
        // Another gateway than this page's: its targets are not listed, because
        // nothing this page would start on them is that gateway's to answer.
        // Asked of its 401 too, and first: the reload comes before the login.
        const mismatch = versionMismatch(res);
        if (mismatch) {
          if (!cancelled) {
            setStale(mismatch);
          }
          return null;
        }
        if (res.status === 401) {
          onUnauthorized();
          return null;
        }
        if (!res.ok) {
          throw new Error(`HTTP ${res.status}`);
        }
        return res.json() as Promise<TargetInfo[]>;
      })
      .then((list) => {
        if (!cancelled && list) {
          setTargets(list);
        }
      })
      .catch(() => {
        if (!cancelled) {
          setLoadError(t("picker.loadFailed"));
        }
      });
    return () => {
      cancelled = true;
    };
  }, [onUnauthorized]);

  if (showThroughput) {
    return (
      <div className="picker-screen">
        <div className="picker-panel throughput-panel">
          <span className="picker-brand">{branding}</span>
          <ThroughputPanel
            closeLabel={t("picker.backToTargets")}
            onClose={() => showScreen(openTarget, false)}
            onUnauthorized={onUnauthorized}
          />
        </div>
      </div>
    );
  }

  // What this browser can take, asked once at load (main.tsx) and stated on its
  // session socket too: the gateway refuses what this greys. And what of it a
  // desktop can follow, which decides the sizes a target offers here.
  const abilities = {
    appleMedia: decodesAppleMedia(),
    rdpGraphics: composesRdpGraphics(),
    rdpH264: decodesRdpH264(),
    rdpVideo: decodesRdpVideo(),
    appleH264: decodesAppleH264(),
    wlshareH264: decodesWlshareH264(),
    wlshareVp9: decodesWlshareVp9(),
    wlsharePlanes: decodesWlshareH264() && presentsPlanesView(),
    audio: decodesAudio(),
    lossless: decodesFlac(),
    runsHevc: runnableDecoders().hevc,
    follows: sizeFollows(),
  };

  return (
    <div className="picker-screen">
      <div className="picker-panel">
        <span className="picker-brand">{branding}</span>
        <h1>{t("picker.heading")}</h1>
        {connectError && (
          <p className="picker-error" role="alert">
            {connectError}
          </p>
        )}
        {loadError && <p className="picker-error">{loadError}</p>}
        {stale && (
          <>
            <p className="picker-error">{stale}</p>
            <button
              type="button"
              className="picker-start"
              onClick={() => location.reload()}
            >
              {t("common.reload")}
            </button>
          </>
        )}
        {targets === null && !loadError && !stale && (
          <p className="picker-hint">{t("picker.loading")}</p>
        )}
        {targets?.length === 0 && (
          <p className="picker-hint">{t("picker.none")}</p>
        )}
        <ul className="picker-list">
          {targets?.map((target) => {
            const connecting = pendingTarget === target.name;
            const open = openTarget === target.name;
            const options = targetOptions(
              target,
              remembered[target.name],
              abilities,
            );
            const optionsId = `picker-options-${target.name}`;
            return (
              <li key={target.name}>
                <button
                  type="button"
                  className="picker-target"
                  aria-expanded={open}
                  aria-controls={optionsId}
                  onClick={() => showScreen(open ? null : target.name, false)}
                  disabled={pendingTarget !== null}
                >
                  <span className="picker-chevron" aria-hidden="true">
                    {open ? "∨" : "›"}
                  </span>
                  <span className="picker-target-text">
                    <span className="picker-target-name">{target.name}</span>
                    <span className="picker-target-meta">
                      {connecting
                        ? t("common.connecting")
                        : [
                            connectionShortLabel(
                              target.protocol,
                              target.subtype,
                            ),
                            `${target.host}:${target.port}`,
                          ].join(" · ")}
                    </span>
                  </span>
                </button>
                {open && (
                  <div className="picker-options" id={optionsId}>
                    {/* The size the desktop will have: a choice where the
                        target offers two here, and stated where it has one. */}
                    {options.sizes.length > 1 ? (
                      <fieldset className="picker-choice">
                        <legend>{t("picker.size")}</legend>
                        {options.sizes.map((size) => (
                          <PickerOption
                            key={size.value}
                            type="radio"
                            name={`picker-size-${target.name}`}
                            checked={options.choices.size === size.value}
                            locked={pendingTarget !== null}
                            onChange={() =>
                              setRemembered((was) =>
                                rememberChoice(
                                  was,
                                  target.name,
                                  "size",
                                  size.value,
                                ),
                              )
                            }
                            label={size.label}
                            note={size.note}
                          />
                        ))}
                      </fieldset>
                    ) : (
                      <StatedChoice
                        heading={t("picker.size")}
                        label={options.sizes[0].label}
                        note={options.sizes[0].note}
                      />
                    )}
                    {/* The remote's sound, where the target offers it. */}
                    {options.soundRow && (
                      <SoundChoice
                        target={target.name}
                        row={options.soundRow}
                        chosen={options.choices.audio}
                        locked={pendingTarget !== null}
                        choose={(audio) =>
                          setRemembered((was) =>
                            rememberChoice(was, target.name, "audio", audio),
                          )
                        }
                      />
                    )}
                    {/* This browser's camera and microphone, offered to the
                        remote where the target has somewhere to put them. */}
                    <DeviceChoices
                      camera={options.cameraRow}
                      microphone={options.microphoneRow}
                      locked={pendingTarget !== null}
                      choose={(device, offered) =>
                        setRemembered((was) =>
                          rememberChoice(was, target.name, device, offered),
                        )
                      }
                    />
                    {/* Where the second of two virtual displays sits, on a
                        target whose host is told. */}
                    {options.placements && (
                      <fieldset className="picker-choice">
                        <legend>{t("picker.secondDisplay")}</legend>
                        <div className="picker-placements">
                          {options.placements.map((placement) => (
                            <label
                              key={placement.value}
                              className="picker-option"
                            >
                              <input
                                type="radio"
                                name={`picker-placement-${target.name}`}
                                checked={
                                  options.choices.placement === placement.value
                                }
                                disabled={pendingTarget !== null}
                                onChange={() =>
                                  setRemembered((was) =>
                                    rememberChoice(
                                      was,
                                      target.name,
                                      "placement",
                                      placement.value,
                                    ),
                                  )
                                }
                              />
                              <span>{placement.label}</span>
                            </label>
                          ))}
                        </div>
                      </fieldset>
                    )}
                    {/* A stream passed in every session is said, not
                        offered. */}
                    {options.passed && (
                      <StatedChoice
                        heading={t("picker.passthrough")}
                        label={options.passed.label}
                        note={options.passed.note}
                      />
                    )}
                    {/* How the host draws the pipeline, on an RDP target
                        with one. */}
                    {options.pipelines && (
                      <PipelineChoice
                        target={target.name}
                        options={options.pipelines}
                        chosen={options.choices.pipeline}
                        locked={pendingTarget !== null}
                        choose={(pipeline) =>
                          setRemembered((was) =>
                            rememberChoice(
                              was,
                              target.name,
                              "pipeline",
                              pipeline,
                            ),
                          )
                        }
                      />
                    )}
                    {/* How a Standard Mac's screens are shown: Screen
                        Sharing Standard's alone. */}
                    <ViewChoice
                      target={target.name}
                      views={options.views}
                      chosen={options.choices.standardView}
                      locked={pendingTarget !== null}
                      choose={(view) =>
                        setRemembered((was) =>
                          rememberChoice(
                            was,
                            target.name,
                            "standardView",
                            view,
                          ),
                        )
                      }
                    />
                    {/* How the target's picture reaches this browser, where
                        it has one to choose: a Mac's or a wlshare desktop's. */}
                    <PictureChoice
                      target={target.name}
                      pictures={options.pictures}
                      kinds={options.pictureKinds}
                      chosen={options.choices.passthrough}
                      locked={pendingTarget !== null}
                      choose={(passthrough) =>
                        setRemembered((was) =>
                          rememberChoice(
                            was,
                            target.name,
                            "passthrough",
                            passthrough,
                          ),
                        )
                      }
                    />
                    {options.blocked && (
                      <p className="picker-error">{options.blocked}</p>
                    )}
                    <button
                      type="button"
                      className="picker-start"
                      onClick={() =>
                        connect(target.name, options.choices, options.sound)
                      }
                      disabled={
                        pendingTarget !== null || options.blocked !== null
                      }
                    >
                      {connecting ? t("common.connecting") : t("picker.start")}
                    </button>
                  </div>
                )}
              </li>
            );
          })}
        </ul>
        {throughputAvailable && (
          <button
            type="button"
            className="picker-logout"
            onClick={() => showScreen(openTarget, true)}
            disabled={pendingTarget !== null}
          >
            {t("throughput.title")}
          </button>
        )}
        <button
          type="button"
          className="picker-logout"
          onClick={onLogout}
          disabled={pendingTarget !== null}
        >
          {t("menu.logout")}
        </button>
        <AppVersion className="app-version" />
      </div>
    </div>
  );
}

// How a Standard Mac's screens are shown: one at a time or Combined Display.
// Screen Sharing Standard's alone; nothing on any other target.
function ViewChoice({
  target,
  views,
  chosen,
  locked,
  choose,
}: {
  target: string;
  views: ViewOption[] | null;
  chosen: Choices["standardView"];
  locked: boolean;
  choose: (view: ViewOption["value"]) => void;
}) {
  if (!views) {
    return null;
  }
  return (
    <fieldset className="picker-choice">
      <legend>{t("picker.displays")}</legend>
      {views.map((view) => (
        <PickerOption
          key={view.value}
          type="radio"
          name={`picker-view-${target}`}
          checked={chosen === view.value}
          locked={locked}
          onChange={() => choose(view.value)}
          label={view.label}
          note={view.note}
        />
      ))}
    </fieldset>
  );
}

// How a Mac's or a wlshare desktop's picture reaches this browser: which of its
// own streams is passed through. One that cannot be had here is greyed, with the
// reason. Where the pictures come in kinds, wlshare's, the kind is chosen first and
// its pictures shown under the chosen one; choosing a kind takes the first of its
// pictures that can be had here. Nothing on a target with no such choice.
function PictureChoice({
  target,
  pictures,
  kinds,
  chosen,
  locked,
  choose,
}: {
  target: string;
  pictures: PictureOption[] | null;
  kinds: PictureKind[] | null;
  chosen: Choices["passthrough"];
  locked: boolean;
  choose: (passthrough: PictureOption["value"]) => void;
}) {
  if (!pictures) {
    return null;
  }
  const radio = (picture: PictureOption, name: string) => (
    <PickerOption
      key={picture.value ?? "tiles"}
      type="radio"
      name={name}
      checked={chosen === picture.value}
      unavailable={picture.disabled}
      locked={locked}
      onChange={() => choose(picture.value)}
      label={picture.label}
      note={picture.note}
    />
  );
  if (!kinds) {
    return (
      <fieldset className="picker-choice">
        <legend>{t("picker.picture")}</legend>
        {pictures.map((picture) => radio(picture, `picker-picture-${target}`))}
      </fieldset>
    );
  }
  return (
    <fieldset className="picker-choice">
      <legend>{t("picker.picture")}</legend>
      {kinds.map((kind) => {
        const current = kind.pictures.some(
          (picture) => picture.value === chosen,
        );
        return (
          <Fragment key={kind.label}>
            <PickerOption
              type="radio"
              name={`picker-picture-kind-${target}`}
              checked={current}
              unavailable={kind.disabled}
              locked={locked}
              onChange={() => {
                const first = kind.pictures.find(
                  (picture) => !picture.disabled,
                );
                if (first) {
                  choose(first.value);
                }
              }}
              label={kind.label}
              note={kind.note}
            />
            {current && (
              <div
                className="picker-suboptions"
                role="radiogroup"
                aria-label={kind.label}
              >
                {kind.pictures.map((picture) =>
                  radio(picture, `picker-picture-${target}`),
                )}
              </div>
            )}
          </Fragment>
        );
      })}
    </fieldset>
  );
}

// A target's sound under it: ticked or not, and under a ticked one the format it
// is sent as. A format this browser cannot play is greyed, with the reason.
function SoundChoice({
  target,
  row,
  chosen,
  locked,
  choose,
}: {
  target: string;
  row: SoundRow;
  chosen: Sound;
  locked: boolean;
  choose: (audio: Sound) => void;
}) {
  return (
    <>
      <PickerOption
        type="checkbox"
        checked={row.checked}
        unavailable={row.disabled}
        locked={locked}
        onChange={(checked) => choose(checked ? "opus" : "off")}
        label={row.label}
        note={row.note}
      />
      {row.checked && (
        <div
          className="picker-suboptions"
          role="radiogroup"
          aria-label={t("picker.soundFormat")}
        >
          {row.formats.map((format) => (
            <PickerOption
              key={format.value}
              type="radio"
              name={`picker-sound-${target}`}
              checked={chosen === format.value}
              unavailable={format.disabled}
              locked={locked}
              onChange={() => choose(format.value)}
              label={format.label}
              note={format.note}
            />
          ))}
        </div>
      )}
    </>
  );
}

// This browser's devices, offered to the remote or not: the camera and the
// microphone, each a tick where the target has somewhere to put it, and nothing
// where it has not. The tick is the offer; the session's menu turns the device on.
function DeviceChoices({
  camera,
  microphone,
  locked,
  choose,
}: {
  camera: DeviceRow | null;
  microphone: DeviceRow | null;
  locked: boolean;
  choose: (device: "camera" | "microphone", offered: boolean) => void;
}) {
  const rows = [
    ["camera", camera],
    ["microphone", microphone],
  ] as const;
  return rows.map(([device, row]) =>
    row ? (
      <PickerOption
        key={device}
        type="checkbox"
        checked={row.checked}
        locked={locked}
        onChange={(checked) => choose(device, checked)}
        label={row.label}
        note={row.note}
      />
    ) : null,
  );
}

// How the host draws the pipeline: high quality, H.264 full screen or H.264 by
// region. One this browser cannot have is greyed, with the reason.
function PipelineChoice({
  target,
  options,
  chosen,
  locked,
  choose,
}: {
  target: string;
  options: PipelineOption[];
  chosen: Pipeline;
  locked: boolean;
  choose: (pipeline: Pipeline) => void;
}) {
  return (
    <fieldset className="picker-choice">
      <legend>{t("picker.graphics")}</legend>
      {options.map((option) => (
        <PickerOption
          key={option.value}
          type="radio"
          name={`picker-pipeline-${target}`}
          checked={chosen === option.value}
          unavailable={option.disabled}
          locked={locked}
          onChange={() => choose(option.value)}
          label={option.label}
          note={option.note}
        />
      ))}
    </fieldset>
  );
}

// One option under a target: its input and label, with what choosing it does
// behind an (i) beside it. One the target offers and this browser cannot have
// is greyed, with the reason said under its label instead, where it is seen
// without asking.
function PickerOption({
  type,
  name,
  checked,
  unavailable = false,
  locked,
  onChange,
  label,
  note,
}: {
  type: "radio" | "checkbox";
  name?: string;
  checked: boolean;
  unavailable?: boolean;
  locked: boolean;
  onChange: (checked: boolean) => void;
  label: string;
  note: string;
}) {
  const noteId = useId();
  return (
    <div className="picker-option-row">
      <label
        className={`picker-option${unavailable ? " picker-option-unavailable" : ""}`}
      >
        <input
          type={type}
          name={name}
          checked={checked}
          disabled={unavailable || locked}
          aria-describedby={unavailable ? undefined : noteId}
          onChange={(e) => onChange(e.target.checked)}
        />
        <span className="picker-option-text">
          <span>{label}</span>
          {unavailable && <span className="picker-option-note">{note}</span>}
        </span>
      </label>
      {!unavailable && <InfoTip id={noteId} about={label} note={note} />}
    </div>
  );
}

// What the session will have where it is no choice: said under its heading,
// with why behind an (i).
function StatedChoice({
  heading,
  label,
  note,
}: {
  heading: string;
  label: string;
  note: string;
}) {
  const noteId = useId();
  return (
    <div className="picker-choice">
      <span className="picker-choice-heading">{heading}</span>
      <div className="picker-option-row">
        <span>{label}</span>
        <InfoTip id={noteId} about={label} note={note} />
      </div>
    </div>
  );
}

// The (i) beside an option: its note, shown over what follows while the button
// is hovered or after it is tapped, and closed by another tap, a tap elsewhere
// or Escape. A note closed under the pointer stays closed until the pointer
// leaves the button, which hovering would otherwise show it again. The note
// stays in the page, hidden, as its option's description.
function InfoTip({
  id,
  about,
  note,
}: {
  id: string;
  about: string;
  note: string;
}) {
  const [open, setOpen] = useState(false);
  const [dismissed, setDismissed] = useState(false);
  const root = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    if (!open) {
      return;
    }
    const outside = (e: PointerEvent) => {
      if (!root.current?.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    const onEscape = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setOpen(false);
        setDismissed(true);
      }
    };
    document.addEventListener("pointerdown", outside);
    document.addEventListener("keydown", onEscape);
    return () => {
      document.removeEventListener("pointerdown", outside);
      document.removeEventListener("keydown", onEscape);
    };
  }, [open]);
  return (
    <span className="picker-info" ref={root}>
      <button
        type="button"
        className="picker-info-button"
        aria-label={t("picker.about", { option: about })}
        aria-expanded={open}
        aria-controls={id}
        data-dismissed={dismissed || undefined}
        onClick={() => {
          setOpen(!open);
          setDismissed(open);
        }}
        onPointerLeave={() => setDismissed(false)}
      >
        i
      </button>
      <span id={id} className="picker-tip" hidden={!open}>
        {note}
      </span>
    </span>
  );
}
