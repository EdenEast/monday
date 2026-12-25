import { Combobox, ComboboxContent, ComboboxEmpty, ComboboxInput, ComboboxList, ComboboxTrigger } from "@ui-sdk/react/combobox";
import { ChevronDown } from "lucide-react";
import { useEffect, useState } from "react";
import { api } from "./api";

/** One app, however it is written: "Slack.exe" and "slack" are the same. Matches `normalize_app` in settings.rs. */
export const appKey = (name: string) => name.trim().toLowerCase().replace(/\.(exe|desktop)$/, "");

/** A text box for an app's name, which suggests the apps with open windows. */
export function AppPicker({ app, setApp, taken }: {
  app: string;
  setApp: (app: string) => void;
  /** Apps not to suggest. */
  taken: readonly string[];
}) {
  const [openApps, setOpenApps] = useState<string[]>([]);
  const [loading, setLoading] = useState(true);
  const [failed, setFailed] = useState(false);

  const refresh = () => {
    setLoading(true);
    void api.openApps().then((apps) => {
      setOpenApps(apps);
      setFailed(false);
    }, () => {
      setOpenApps([]);
      setFailed(true);
    }).finally(() => setLoading(false));
  };
  useEffect(refresh, []);

  const skip = new Set(taken.map(appKey));
  return (
    <Combobox items={openApps.filter((name) => !skip.has(appKey(name)))} value={app || null} query={app} allowCustomValue
      onQueryChange={setApp} onValueChange={(value) => setApp(value ?? "")}
      onOpenChange={(open) => { if (open) refresh(); }}>
      <div className="paste-app-input">
        <ComboboxInput aria-label="Application name" placeholder="Choose or type an application" />
        <ComboboxTrigger aria-label="Show open applications">
          <ChevronDown size={14} aria-hidden="true" />
        </ComboboxTrigger>
      </div>
      <ComboboxContent className="paste-app-options">
        <ComboboxList aria-label="Open applications" />
        <ComboboxEmpty className="paste-app-empty">
          {loading ? "Finding open applications…"
            : failed ? "Could not list open apps. You can still type an application name."
            : "No matching open apps. You can still type an application name."}
        </ComboboxEmpty>
      </ComboboxContent>
    </Combobox>
  );
}
