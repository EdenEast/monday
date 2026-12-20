import { Monitor, Moon, Sun } from "lucide-react";
import { useId, type ReactNode } from "react";
import type { AppearanceMode, AppearancePrefs } from "./theme";

const MODES: readonly { value: AppearanceMode; label: string; icon: ReactNode }[] = [
  { value: "system", label: "Match system", icon: <Monitor size={16} aria-hidden="true" /> },
  { value: "dark", label: "Dark", icon: <Moon size={16} aria-hidden="true" /> },
  { value: "light", label: "Light", icon: <Sun size={16} aria-hidden="true" /> },
];

/** Settings › Appearance page: calm V13 theme switcher and speaker-name colour option. */
export function AppearancePage({
  appearance,
  updateAppearance,
  openReading,
  openWelcome,
}: {
  appearance: AppearancePrefs;
  updateAppearance: (patch: Partial<AppearancePrefs>) => void;
  openReading: () => void;
  openWelcome: () => void;
}) {
  const speakerColoursId = useId();
  const speakerColoursDescId = useId();

  return (
    <div className="appear-page">
      <div className="dbody-head">
        <div>
          <h3>Appearance</h3>
        </div>
      </div>

      <div className="field">
        <div>
          <strong>Theme</strong>
          <small>Choose the colour scheme for the workspace.</small>
        </div>
        <div className="theme-choices" role="group" aria-label="Theme">
          {MODES.map((m) => (
            <button
              key={m.value}
              type="button"
              className={appearance.mode === m.value ? "theme-choice on" : "theme-choice"}
              aria-pressed={appearance.mode === m.value}
              onClick={() => updateAppearance({ mode: m.value })}
            >
              {m.icon}
              {m.label}
            </button>
          ))}
        </div>
      </div>

      <div className="field">
        <div>
          <label className="field-label" htmlFor={speakerColoursId}>
            <strong>Colour speaker names</strong>
          </label>
          <small id={speakerColoursDescId}>
            Give each speaker's name its own colour in the transcript, note citations and Speakers panel. Turn off for neutral names.
          </small>
        </div>
        <button
          id={speakerColoursId}
          type="button"
          className="toggle"
          role="switch"
          aria-checked={appearance.colourSpeakerNames}
          aria-describedby={speakerColoursDescId}
          onClick={() => updateAppearance({ colourSpeakerNames: !appearance.colourSpeakerNames })}
        />
      </div>

      <div className="field">
        <div>
          <strong>Setup guide</strong>
          <small>Re-open the quick setup to review appearance, default voice model and how dictation is cleaned up.</small>
        </div>
        <button type="button" className="btn" onClick={openWelcome}>Run setup guide</button>
      </div>

      <p className="appear-reading-note">
        Reading font, text size, line spacing and width are under{" "}
        <button type="button" className="link-btn" onClick={openReading}>Reading</button>.
      </p>
    </div>
  );
}
