import { Dialog, DialogBackdrop, DialogContent, DialogTitle } from "@ui-sdk/react/dialog";
import { Check, Monitor, Moon, Sun } from "lucide-react";
import { useEffect, useId, useMemo, useRef, useState, type ReactNode } from "react";
import appIcon from "../src-tauri/icons/icon.svg";
import { api } from "./api";
import type { CleanupModel, Devices, Overview, Pack, SettingChange, SpeechModel } from "./bindings";
import { languageName, useHarnesses } from "./providers";
import { DeviceSelect, MicTest, ShortcutControl, useShortcutCapture } from "./SetupControls";
import { fileSize, keyLabel, percent, sentTo } from "./text";
import type { AppearanceMode, AppearancePrefs } from "./theme";

/** Curated first-run speech models shown before expanding the full catalogue. */
const FEATURED_SPEECH: readonly { id: SpeechModel; badge: string }[] = [
  { id: "parakeet-ultra", badge: "Recommended" },
  { id: "cohere-v2-nano", badge: "Compact" },
  { id: "parakeet-110m", badge: "Fastest" },
  { id: "cohere-v2", badge: "Most accurate" },
];

const APPEARANCE_MODES: readonly { value: AppearanceMode; label: string; desc: string; icon: ReactNode }[] = [
  { value: "system", label: "Match system", desc: "Follows OS theme", icon: <Monitor size={18} aria-hidden="true" /> },
  { value: "light", label: "Light", desc: "Paper and dark ink", icon: <Sun size={18} aria-hidden="true" /> },
  { value: "dark", label: "Dark", desc: "Low-glare charcoal", icon: <Moon size={18} aria-hidden="true" /> },
];

type StepId = "welcome" | "audio" | "voice" | "cleanup" | "try";

type Run = (request: Promise<unknown>) => void;

export function WelcomeSetup({
  open,
  preview,
  overview,
  appearance,
  updateAppearance,
  onClose,
  run,
}: {
  open: boolean;
  preview: boolean;
  overview: Overview;
  appearance: AppearancePrefs;
  updateAppearance: (patch: Partial<AppearancePrefs>) => void;
  onClose: () => void;
  run: Run;
}) {
  const mobile = overview.settings.mobile;
  const steps = useMemo<readonly { id: StepId; label: string }[]>(() => (
    mobile
      ? [
        { id: "welcome", label: "Welcome" },
        { id: "audio", label: "Microphone" },
        { id: "voice", label: "Voice model" },
        { id: "try", label: "Finish" },
      ]
      : [
        { id: "welcome", label: "Welcome" },
        { id: "audio", label: "Mic & shortcuts" },
        { id: "voice", label: "Voice model" },
        { id: "cleanup", label: "Cleanup model" },
        { id: "try", label: "Try it" },
      ]
  ), [mobile]);

  const [stepIndex, setStepIndex] = useState(0);
  const [speech, setSpeech] = useState<SpeechModel>(overview.models.inUse);
  const [showAllSpeech, setShowAllSpeech] = useState(false);
  // The guide sets up Everyday, the mode used wherever no other is.
  const { mode: everyday, to: everydayTo } = overview.settings.dictation.modes[0]!;
  // What writes Everyday now. The guide offers the models on this device, and
  // a provider only to keep the one in use.
  const writesNow: CleanupModel | "provider" | undefined = everyday.language.runsOn === "device"
    ? overview.models.cleanup.find(({ id }) => id === everyday.language.model)?.id
    : everyday.way === "exact" ? undefined : "provider";
  const firstChoice = writesNow ?? overview.models.cleanup[0]?.id ?? "s1-mini";
  const { list: harnesses } = useHarnesses(open && writesNow === "provider");
  const providerName = languageName(everyday.language, overview.models.cleanup, harnesses);
  const [cleanupOn, setCleanupOn] = useState<boolean>(everyday.way !== "exact");
  const [cleanupModel, setCleanupModel] = useState<CleanupModel | "provider">(firstChoice);
  const [devices, setDevices] = useState<Devices>({ inputs: [], outputs: [] });
  const [practiceText, setPracticeText] = useState("");

  const bodyRef = useRef<HTMLDivElement>(null);
  const headingRef = useRef<HTMLHeadingElement>(null);

  useEffect(() => {
    if (!open) return;
    setStepIndex(0);
    setSpeech(overview.models.inUse);
    setShowAllSpeech(false);
    setCleanupOn(everyday.way !== "exact");
    setCleanupModel(firstChoice);
    setPracticeText("");
    let active = true;
    api.devices().then((list) => { if (active) setDevices(list); }, () => {});
    return () => { active = false; };
    // Reset only when the dialog opens.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);

  // Move focus to the step heading and reset scroll when changing steps.
  const prevStep = useRef(stepIndex);
  useEffect(() => {
    if (!open || prevStep.current === stepIndex) return;
    prevStep.current = stepIndex;
    bodyRef.current?.scrollTo({ top: 0 });
    headingRef.current?.focus();
  }, [open, stepIndex]);

  const speakerToggleId = useId();
  const currentStep = steps[Math.min(stepIndex, steps.length - 1)]?.id ?? "welcome";
  const isLast = stepIndex >= steps.length - 1;
  const audioStepActive = open && currentStep === "audio" && !preview;
  const { capturing, problem: shortcutProblem } = useShortcutCapture(overview.settings, run, audioStepActive);

  const featuredIds = useMemo(() => new Set(FEATURED_SPEECH.map((item) => item.id)), []);
  const badgeForSpeech = (id: SpeechModel) => FEATURED_SPEECH.find((item) => item.id === id)?.badge;

  const visibleSpeech = useMemo(() => {
    if (showAllSpeech) return overview.models.speech;
    const curated = overview.models.speech.filter((m) => featuredIds.has(m.id) || m.id === speech);
    return curated.length > 0 ? curated : overview.models.speech;
  }, [overview.models.speech, showAllSpeech, featuredIds, speech]);

  const selectedSpeechInfo = overview.models.speech.find((m) => m.id === speech) ?? overview.models.speech[0];
  /** `undefined` for a provider, which has nothing to download. */
  const selectedCleanupInfo = cleanupModel === "provider" ? undefined
    : overview.models.cleanup.find((m) => m.id === cleanupModel) ?? overview.models.cleanup[0];

  const anySpeechInstalled = overview.models.speech.some((m) => m.installed);
  const needsShared = !anySpeechInstalled;
  const speechNeedsDownload = Boolean(selectedSpeechInfo && !selectedSpeechInfo.installed);
  const cleanupNeedsDownload = Boolean(!mobile && cleanupOn && selectedCleanupInfo && !selectedCleanupInfo.installed);

  const speechBytesToDownload = speechNeedsDownload && selectedSpeechInfo
    ? selectedSpeechInfo.size + (needsShared ? overview.models.sharedSize : 0)
    : 0;
  const cleanupBytesToDownload = cleanupNeedsDownload && selectedCleanupInfo
    ? selectedCleanupInfo.size
    : 0;
  const totalDownloadBytes = speechBytesToDownload + cleanupBytesToDownload;

  const activeDownload = overview.models.download;
  const downloadFailed = overview.models.failed;
  const isDownloading = activeDownload !== null;

  const packName = (pack: Pack) =>
    overview.models.speech.find((m) => m.id === pack)?.name
    ?? overview.models.cleanup.find((m) => m.id === pack)?.name
    ?? pack;

  const changeSetting = (change: SettingChange) => {
    if (preview) return;
    run(api.changeSetting(change));
  };

  async function saveModelChoices(willDownload: boolean) {
    if (selectedSpeechInfo?.installed || !overview.models.ready) {
      // Send even when `speech === overview.models.inUse` so any pending switch
      // from an earlier "Download now" click is cleared on the backend.
      await api.changeSetting({ kind: "speechModel", speech });
    } else if (willDownload && speech !== overview.models.inUse) {
      // Keep the current working model active until the chosen download completes.
      await api.changeSetting({ kind: "speechModelWhenReady", speech });
    }
    if (!mobile) {
      const wasOn = everyday.way !== "exact";
      // A model that still has to download does not replace one that works.
      // It does replace a provider, since the words must stay here from now on.
      const switchTo = cleanupOn && cleanupModel !== "provider" && cleanupModel !== writesNow
        && (selectedCleanupInfo?.installed || willDownload || !wasOn || writesNow === "provider")
        ? cleanupModel : undefined;
      if (cleanupOn !== wasOn || switchTo) {
        // Everyday keeps its instructions, if the model can follow them.
        const followsOwn = everyday.way === "instructions" && (!switchTo || selectedCleanupInfo?.followsInstructions);
        await api.changeSetting({
          kind: "saveMode",
          mode: {
            ...everyday,
            way: !cleanupOn ? "exact" : followsOwn ? "instructions" : "tidy",
            language: switchTo ? { runsOn: "device", model: switchTo, thinking: null } : everyday.language,
          },
        });
      }
    }
  }

  function queueSelectedDownloads() {
    if (preview) return;
    const work = async () => {
      await saveModelChoices(true);
      if (speechNeedsDownload) {
        await api.downloadModels(speech);
      }
      if (cleanupNeedsDownload && selectedCleanupInfo) {
        await api.downloadModels(selectedCleanupInfo.id);
      }
    };
    run(work());
  }

  function finish(startDownload: boolean) {
    if (preview) {
      run(api.dismissWelcome());
      onClose();
      return;
    }

    const work = async () => {
      await saveModelChoices(startDownload);
      await api.changeSetting({ kind: "setupCompleted", done: true });

      if (startDownload) {
        if (speechNeedsDownload) {
          await api.downloadModels(speech);
        }
        if (cleanupNeedsDownload && selectedCleanupInfo) {
          await api.downloadModels(selectedCleanupInfo.id);
        }
      }
    };

    run(work());
    onClose();
  }

  function skip() {
    if (preview) {
      run(api.dismissWelcome());
      onClose();
      return;
    }
    run(api.changeSetting({ kind: "setupCompleted", done: true }));
    onClose();
  }

  const appearanceLabel = appearance.mode === "system"
    ? "Match system"
    : appearance.mode === "dark"
      ? "Dark"
      : "Light";

  const speechReadyForPractice = Boolean(
    speech === overview.models.inUse && selectedSpeechInfo?.installed && overview.models.ready,
  );
  const speechInstalledNotActive = Boolean(
    !preview && selectedSpeechInfo?.installed && speech !== overview.models.inUse,
  );

  return (
    <Dialog
      open={open}
      onOpenChange={(next, details) => {
        if (next) return;
        // Prevent accidental backdrop clicks from dismissing first-run setup.
        if (details.reason === "outside-press") return;
        // During shortcut capture, Escape cancels capture rather than closing setup.
        if (capturing !== null) return;
        // On a true first run, require an explicit Skip or Finish click.
        if (overview.showWelcome && !preview) return;
        skip();
      }}
    >
      <DialogBackdrop className="backdrop" />
      <DialogContent className="dialog welcome-dialog" aria-label="Quick setup">
        <div className="welcome-chrome">
          <div className="welcome-brand">
            <img className="welcome-mark" src={appIcon} alt="" aria-hidden="true" />
            <DialogTitle>Monday quick setup</DialogTitle>
          </div>
          {preview && (
            <span className="welcome-badge" role="status">
              Preview mode · changes will not be saved
            </span>
          )}
        </div>

        <nav className="welcome-steps" aria-label="Setup steps">
          {steps.map((step, index) => {
            const done = index < stepIndex;
            const current = index === stepIndex;
            return (
              <button
                key={step.id}
                type="button"
                className="welcome-step-pill"
                aria-current={current ? "step" : undefined}
                data-done={done || undefined}
                onClick={() => setStepIndex(index)}
              >
                <span className="welcome-step-num" aria-hidden="true">
                  {done ? <Check size={12} /> : index + 1}
                </span>
                <span>{step.label}</span>
              </button>
            );
          })}
        </nav>

        <div className="welcome-body" ref={bodyRef}>
          {currentStep === "welcome" && (
            <div className="welcome-pane">
              <h2 className="welcome-heading" ref={headingRef} tabIndex={-1}>Welcome to Monday</h2>
              <p className="welcome-sub">
                Pick an appearance, check your microphone, and choose your default models. You can change any of these later in Settings.
              </p>

              <div className="welcome-section-label">Appearance</div>
              <div className="welcome-seg" role="group" aria-label="Theme">
                {APPEARANCE_MODES.map((m) => (
                  <button
                    key={m.value}
                    type="button"
                    className="welcome-choice centered"
                    aria-pressed={appearance.mode === m.value}
                    onClick={() => updateAppearance({ mode: m.value })}
                  >
                    <span className="welcome-choice-icon">{m.icon}</span>
                    <span className="welcome-choice-title">{m.label}</span>
                    <span className="welcome-choice-desc">{m.desc}</span>
                  </button>
                ))}
              </div>

              <div className="welcome-toggle-card">
                <div className="welcome-toggle-text">
                  <label htmlFor={speakerToggleId}><strong>Colour speaker names</strong></label>
                  <span>Give each speaker's name its own colour in transcripts and the Speakers panel.</span>
                </div>
                <button
                  id={speakerToggleId}
                  type="button"
                  className="toggle"
                  role="switch"
                  aria-checked={appearance.colourSpeakerNames}
                  onClick={() => updateAppearance({ colourSpeakerNames: !appearance.colourSpeakerNames })}
                />
              </div>

              <div
                className="welcome-preview"
                data-colour={appearance.colourSpeakerNames ? "true" : "false"}
                aria-label="Transcript preview"
              >
                <div className="welcome-preview-line">
                  <span className="welcome-spk s0">You</span>
                  <span>Let's review the release checklist before Friday.</span>
                </div>
                <div className="welcome-preview-line">
                  <span className="welcome-spk s1">Priya</span>
                  <span>Models and shortcuts are ready to test.</span>
                </div>
              </div>
            </div>
          )}

          {currentStep === "audio" && (
            <div className="welcome-pane">
              <h2 className="welcome-heading" ref={headingRef} tabIndex={-1}>
                {mobile ? "Check your microphone" : "Microphone and shortcuts"}
              </h2>
              <p className="welcome-sub">
                {mobile
                  ? "Test your microphone so Monday hears you clearly."
                  : "Make sure Monday hears your microphone and your shortcuts work."}
              </p>

              <div className="welcome-card-group">
                {!mobile && (
                  <div className="field">
                    <div>
                      <strong>Microphone</strong>
                      <small>
                        {preview
                          ? "Preview mode tests your saved microphone without changing settings."
                          : "Used for your voice in meetings and dictation."}
                      </small>
                    </div>
                    <DeviceSelect
                      label="Microphone"
                      chosen={overview.settings.mic}
                      names={devices.inputs}
                      disabled={preview}
                      choose={(device) => changeSetting({ kind: "mic", device })}
                    />
                  </div>
                )}

                <MicTest
                  mic={overview.settings.mic}
                  recording={overview.recording !== null}
                  mobile={mobile}
                />
              </div>

              {!mobile && (
                <div className="welcome-card-group">
                  {overview.settings.shortcutsError !== null && (
                    <p className="setting-problem" role="alert">{overview.settings.shortcutsError}</p>
                  )}
                  <div className="field">
                    <div>
                      <strong>Dictate shortcut</strong>
                      <small>Hold to talk, or tap to dictate hands-free into any app.</small>
                    </div>
                    <ShortcutControl
                      which="dictate"
                      name="dictation"
                      setting={overview.settings.dictate}
                      mode={overview.settings.shortcuts}
                      canConfigure={overview.settings.canConfigureShortcuts}
                      configure={() => { if (!preview) run(api.configureShortcuts()); }}
                      portalId="dictate"
                      command="dictate"
                      problem={capturing === "dictate" ? shortcutProblem : undefined}
                      readOnly={preview}
                      run={run}
                      change={changeSetting}
                    />
                  </div>

                  <div className="field">
                    <div>
                      <strong>Recording shortcut</strong>
                      <small>Starts and stops a meeting recording from any app.</small>
                    </div>
                    <ShortcutControl
                      which="record"
                      name="recording"
                      setting={overview.settings.record}
                      mode={overview.settings.shortcuts}
                      canConfigure={overview.settings.canConfigureShortcuts}
                      configure={() => { if (!preview) run(api.configureShortcuts()); }}
                      portalId="record"
                      command="toggle"
                      problem={capturing === "record" ? shortcutProblem : undefined}
                      readOnly={preview}
                      run={run}
                      change={changeSetting}
                    />
                  </div>
                </div>
              )}
            </div>
          )}

          {currentStep === "voice" && (
            <div className="welcome-pane">
              <h2 className="welcome-heading" ref={headingRef} tabIndex={-1}>Choose a default voice model</h2>
              <p className="welcome-sub">
                {needsShared
                  ? `Shared speaker detection (${fileSize(overview.models.sharedSize)}) downloads once alongside your first voice model.`
                  : "Shared speaker detection is already installed."}
              </p>

              <fieldset className="welcome-radio-group">
                <legend className="sr-only">Default voice model</legend>
                {visibleSpeech.map((model) => {
                  const selected = speech === model.id;
                  const badge = badgeForSpeech(model.id);
                  return (
                    <label key={model.id} className={selected ? "welcome-radio-card on" : "welcome-radio-card"}>
                      <input
                        type="radio"
                        name="welcome-speech"
                        value={model.id}
                        checked={selected}
                        onChange={() => setSpeech(model.id)}
                      />
                      <span className="welcome-radio-dot" aria-hidden="true" />
                      <span className="welcome-radio-body">
                        <span className="welcome-model-row">
                          <span className="welcome-choice-title">
                            {model.name}
                            {badge && <span className="welcome-tag">{badge}</span>}
                            {model.installed && <span className="welcome-tag installed">Installed</span>}
                          </span>
                          <span className="welcome-choice-meta">
                            {fileSize(model.size)} · {model.languages}
                          </span>
                        </span>
                        <span className="welcome-choice-desc">{model.about}</span>
                      </span>
                    </label>
                  );
                })}
              </fieldset>

              {(overview.models.speech.length > visibleSpeech.length || showAllSpeech) && (
                <button
                  type="button"
                  className="link-btn welcome-expand"
                  onClick={() => setShowAllSpeech((prev) => !prev)}
                >
                  {showAllSpeech
                    ? "Show recommended models only"
                    : `Show all ${overview.models.speech.length} voice models`}
                </button>
              )}
            </div>
          )}

          {currentStep === "cleanup" && !mobile && (
            <div className="welcome-pane">
              <h2 className="welcome-heading" ref={headingRef} tabIndex={-1}>Dictation cleanup</h2>
              <p className="welcome-sub">
                Choose whether a cleanup model tidies punctuation and filler words after you dictate.
              </p>

              <div className="welcome-seg two-col" role="group" aria-label="Dictation cleanup">
                <button
                  type="button"
                  className="welcome-choice centered"
                  aria-pressed={cleanupOn}
                  onClick={() => setCleanupOn(true)}
                >
                  <span className="welcome-choice-title">Tidy dictation</span>
                  <span className="welcome-choice-desc">Fixes punctuation and filler words after you speak.</span>
                </button>
                <button
                  type="button"
                  className="welcome-choice centered"
                  aria-pressed={!cleanupOn}
                  onClick={() => setCleanupOn(false)}
                >
                  <span className="welcome-choice-title">No cleanup model</span>
                  <span className="welcome-choice-desc">Pastes words as heard. Uses less disk space.</span>
                </button>
              </div>

              {cleanupOn && (
                <>
                  <div className="welcome-section-label">Default cleanup model</div>
                  <fieldset className="welcome-radio-group">
                    <legend className="sr-only">Default cleanup model</legend>
                    {writesNow === "provider" && (
                      <label className={cleanupModel === "provider" ? "welcome-radio-card on" : "welcome-radio-card"}>
                        <input
                          type="radio"
                          name="welcome-cleanup"
                          value="provider"
                          checked={cleanupModel === "provider"}
                          onChange={() => setCleanupModel("provider")}
                        />
                        <span className="welcome-radio-dot" aria-hidden="true" />
                        <span className="welcome-radio-body">
                          <span className="welcome-model-row">
                            <span className="welcome-choice-title">
                              {providerName}
                              <span className="welcome-tag">In use now</span>
                            </span>
                            <span className="welcome-choice-meta">{sentTo(everydayTo)}</span>
                          </span>
                          <span className="welcome-choice-desc">
                            {everydayTo === "thisDevice" ? "Keeps what Everyday uses now." : "Keeps what Everyday uses now. Pick a model below to keep your words on this device."}
                          </span>
                        </span>
                      </label>
                    )}
                    {overview.models.cleanup.map((model) => {
                      const selected = cleanupModel === model.id;
                      return (
                        <label key={model.id} className={selected ? "welcome-radio-card on" : "welcome-radio-card"}>
                          <input
                            type="radio"
                            name="welcome-cleanup"
                            value={model.id}
                            checked={selected}
                            onChange={() => setCleanupModel(model.id)}
                          />
                          <span className="welcome-radio-dot" aria-hidden="true" />
                          <span className="welcome-radio-body">
                            <span className="welcome-model-row">
                              <span className="welcome-choice-title">
                                {model.name}
                                {model.id === "s1-mini" && <span className="welcome-tag">Recommended</span>}
                                {model.installed && <span className="welcome-tag installed">Installed</span>}
                              </span>
                              <span className="welcome-choice-meta">
                                {fileSize(model.size)} · {model.languages}
                              </span>
                            </span>
                            <span className="welcome-choice-desc">{model.about}</span>
                          </span>
                        </label>
                      );
                    })}
                  </fieldset>
                </>
              )}
            </div>
          )}

          {currentStep === "try" && (
            <div className="welcome-pane">
              <h2 className="welcome-heading" ref={headingRef} tabIndex={-1}>
                {mobile ? "Ready to start" : "Try dictation"}
              </h2>
              <p className="welcome-sub">
                {mobile
                  ? "Review your choices below, then start downloading or open Monday."
                  : speechReadyForPractice
                    ? "Click the box below, press your Dictate shortcut, and speak a short sentence."
                    : "Start the download below to test dictation right here, or continue into Monday while it downloads."}
              </p>

              {isDownloading && activeDownload && (
                <div className="welcome-download-box" role="status">
                  <div className="welcome-model-row">
                    <strong>Downloading {packName(activeDownload.pack)}</strong>
                    <span className="welcome-choice-meta">
                      {fileSize(activeDownload.done)} of {fileSize(activeDownload.total)} ({percent(activeDownload.done / Math.max(1, activeDownload.total))})
                    </span>
                  </div>
                  <progress value={activeDownload.done} max={Math.max(1, activeDownload.total)} aria-label="Model download progress" />
                  {overview.models.queued.length > 0 && (
                    <small>Next in queue: {overview.models.queued.map(packName).join(", ")}</small>
                  )}
                  {!preview && (
                    <div className="welcome-download-actions">
                      <button type="button" className="btn ghost" onClick={() => run(api.cancelModelDownload())}>
                        Cancel download
                      </button>
                    </div>
                  )}
                </div>
              )}

              {downloadFailed && !isDownloading && (
                <div className="welcome-download-box error" role="alert">
                  <p className="setting-problem" style={{ margin: 0 }}>
                    Could not download {packName(downloadFailed.pack)}: {downloadFailed.error}
                  </p>
                  {!preview && (
                    <button type="button" className="btn" onClick={queueSelectedDownloads}>
                      Retry download
                    </button>
                  )}
                </div>
              )}

              {!mobile && (
                <div className="welcome-practice">
                  <div className="welcome-practice-head">
                    <strong>Practice box</strong>
                    {overview.settings.dictate.keys && (
                      <kbd>{keyLabel(overview.settings.dictate.keys)}</kbd>
                    )}
                  </div>
                  <textarea
                    className="welcome-practice-input"
                    rows={3}
                    value={practiceText}
                    onChange={({ currentTarget }) => setPracticeText(currentTarget.value)}
                    placeholder={
                      speechReadyForPractice
                        ? "Click here, hold your Dictate shortcut, and say: “Send the updated schedule to Priya before noon.”"
                        : speechInstalledNotActive
                          ? `Click “Use ${selectedSpeechInfo?.name} now” below to try it here.`
                          : "Available as soon as your voice model finishes downloading."
                    }
                    disabled={!speechReadyForPractice && !preview}
                  />
                  {speechInstalledNotActive && selectedSpeechInfo && (
                    <button
                      type="button"
                      className="btn"
                      onClick={() => run(api.changeSetting({ kind: "speechModel", speech }))}
                    >
                      Use {selectedSpeechInfo.name} now
                    </button>
                  )}
                  {!speechReadyForPractice && !speechInstalledNotActive && !isDownloading && totalDownloadBytes > 0 && !preview && (
                    <button type="button" className="btn" onClick={queueSelectedDownloads}>
                      Download now ({fileSize(totalDownloadBytes)})
                    </button>
                  )}
                </div>
              )}

              <div className="welcome-summary">
                <div className="welcome-sum-row">
                  <span>Appearance</span>
                  <span className="welcome-sum-val">{appearanceLabel}</span>
                </div>
                <div className="welcome-sum-row">
                  <span>Voice model</span>
                  <span className="welcome-sum-val">
                    {selectedSpeechInfo?.name}
                    {selectedSpeechInfo?.installed ? " (installed)" : ` (${fileSize(selectedSpeechInfo?.size ?? 0)})`}
                  </span>
                </div>
                {needsShared && speechNeedsDownload && (
                  <div className="welcome-sum-row">
                    <span>Speaker detection</span>
                    <span className="welcome-sum-val">Shared ({fileSize(overview.models.sharedSize)})</span>
                  </div>
                )}
                {!mobile && (
                  <div className="welcome-sum-row">
                    <span>Dictation cleanup</span>
                    <span className="welcome-sum-val">
                      {cleanupOn && cleanupModel === "provider" ? `${providerName} · ${sentTo(everydayTo)}`
                        : cleanupOn ? `${selectedCleanupInfo?.name}${selectedCleanupInfo?.installed ? " (installed)" : ` (${fileSize(selectedCleanupInfo?.size ?? 0)})`}`
                        : "Off"}
                    </span>
                  </div>
                )}
                <div className="welcome-sum-row total">
                  <span>Download size</span>
                  <span className="welcome-sum-val">
                    {totalDownloadBytes > 0 ? fileSize(totalDownloadBytes) : "Already installed"}
                  </span>
                </div>
              </div>
            </div>
          )}
        </div>

        <div className="welcome-foot">
          <button type="button" className="btn ghost" onClick={skip}>
            {preview ? "Close preview" : "Skip setup"}
          </button>
          <div className="welcome-actions">
            {stepIndex > 0 && (
              <button type="button" className="btn" onClick={() => setStepIndex((i) => Math.max(0, i - 1))}>
                Back
              </button>
            )}
            {isLast ? (
              <>
                {totalDownloadBytes > 0 && !isDownloading && (
                  <button type="button" className="btn" onClick={() => finish(false)}>
                    Open without downloading
                  </button>
                )}
                <button type="button" className="btn primary" onClick={() => finish(totalDownloadBytes > 0)}>
                  {totalDownloadBytes > 0 && !isDownloading ? "Download & open Monday" : "Open Monday"}
                </button>
              </>
            ) : (
              <button type="button" className="btn primary" onClick={() => setStepIndex((i) => Math.min(steps.length - 1, i + 1))}>
                Next
              </button>
            )}
          </div>
        </div>
      </DialogContent>
    </Dialog>
  );
}
