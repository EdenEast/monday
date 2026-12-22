import { Dialog, DialogBackdrop, DialogContent, DialogDescription, DialogTitle } from "@ui-sdk/react/dialog";
import { Download, Upload } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { api } from "./api";
import type { ImportStrategy, SettingsExportOptions, SettingsImportPreview, SettingsImportResult } from "./bindings";
import { parseReadingPrefs, type ReadingPrefs } from "./reading";
import { parseAppearancePrefs, type AppearancePrefs } from "./theme";

export type ImportScope = "all" | "words" | "modes";

/** Plain summary of what an import applied. */
export function formatImportSummary(result: SettingsImportResult): string {
  const parts: string[] = [];
  if (result.settingsImported) parts.push("settings");
  if (result.modesReplaced) {
    parts.push(`${result.modesAdded} ${result.modesAdded === 1 ? "mode" : "modes"} (replaced)`);
  } else if (result.modesAdded > 0 || result.modesSkipped > 0) {
    const skipped = result.modesSkipped > 0 ? `, ${result.modesSkipped} skipped` : "";
    parts.push(`${result.modesAdded} ${result.modesAdded === 1 ? "mode" : "modes"}${skipped}`);
  }
  if (result.wordRulesReplaced) {
    parts.push(`${result.wordRulesAdded} word ${result.wordRulesAdded === 1 ? "rule" : "rules"} (replaced)`);
  } else if (result.wordRulesAdded > 0 || result.wordRulesSkipped > 0) {
    const skipped = result.wordRulesSkipped > 0 ? `, ${result.wordRulesSkipped} skipped` : "";
    parts.push(`${result.wordRulesAdded} word ${result.wordRulesAdded === 1 ? "rule" : "rules"}${skipped}`);
  }
  if (parts.length === 0) return "Nothing new was imported.";
  return `Imported ${parts.join(", ")}.`;
}

/** Applies any appearance and reading preferences returned from an import. */
export function applyImportedWindowPrefs(
  result: SettingsImportResult,
  updateAppearance?: (patch: Partial<AppearancePrefs>) => void,
  updateReading?: (patch: Partial<ReadingPrefs>) => void,
): void {
  if (result.appearance && updateAppearance) {
    const patch = parseAppearancePrefs(result.appearance);
    if (Object.keys(patch).length > 0) updateAppearance(patch);
  }
  if (result.reading && updateReading) {
    const patch = parseReadingPrefs(result.reading);
    if (Object.keys(patch).length > 0) updateReading(patch);
  }
}

/** Shared export/import state and handlers with a busy guard and unmount cleanup. */
export function useSettingsTransfer(scope: ImportScope) {
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState<string>();
  const [problem, setProblem] = useState<string>();
  const [preview, setPreview] = useState<SettingsImportPreview | null>(null);
  const mounted = useRef(true);
  const activeToken = useRef<number | null>(null);

  useEffect(() => {
    activeToken.current = preview?.token ?? null;
  }, [preview]);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      if (activeToken.current !== null) {
        void api.cancelSettingsImport(activeToken.current);
        activeToken.current = null;
      }
    };
  }, []);

  async function runExport(options: SettingsExportOptions, label: string) {
    if (busy) return;
    setBusy(true);
    setProblem(undefined);
    setStatus(undefined);
    try {
      const fileName = await api.exportSettings(options);
      if (mounted.current && fileName !== null) setStatus(`Exported ${label} to ${fileName}.`);
    } catch (error) {
      if (mounted.current) setProblem(String(error));
    } finally {
      if (mounted.current) setBusy(false);
    }
  }

  async function runPickImport() {
    if (busy) return;
    setBusy(true);
    setProblem(undefined);
    setStatus(undefined);
    try {
      const picked = await api.pickSettingsImport();
      if (picked === null) return;
      if (!mounted.current) {
        void api.cancelSettingsImport(picked.token);
        return;
      }
      if (scope === "words" && picked.wordRulesCount === null) {
        void api.cancelSettingsImport(picked.token);
        setProblem("This file does not contain a word list.");
        return;
      }
      if (scope === "modes" && picked.modesCount === null) {
        void api.cancelSettingsImport(picked.token);
        setProblem("This file does not contain any dictation modes.");
        return;
      }
      setPreview(picked);
    } catch (error) {
      if (mounted.current) setProblem(String(error));
    } finally {
      if (mounted.current) setBusy(false);
    }
  }

  return { busy, status, setStatus, problem, setProblem, preview, setPreview, runExport, runPickImport };
}

function exportLabel(settings: boolean, modes: boolean, wordList: boolean): string {
  const parts: string[] = [];
  if (settings) parts.push("settings");
  if (modes) parts.push("modes");
  if (wordList) parts.push("word list");
  return parts.join(", ") || "settings";
}

/** Export and import section in Settings → Storage. */
export function SettingsTransferSection({ appearance, updateAppearance, reading, updateReading }: {
  appearance: AppearancePrefs;
  updateAppearance: (patch: Partial<AppearancePrefs>) => void;
  reading: ReadingPrefs;
  updateReading: (patch: Partial<ReadingPrefs>) => void;
}) {
  const [exportSettings, setExportSettings] = useState(true);
  const [exportModes, setExportModes] = useState(true);
  const [exportWordList, setExportWordList] = useState(true);
  const { busy, status, setStatus, problem, setProblem, preview, setPreview, runExport, runPickImport } = useSettingsTransfer("all");

  const canExport = exportSettings || exportModes || exportWordList;

  return (
    <>
      <div className="settings-group">Import and export</div>

      <div className="field transfer-field">
        <div>
          <strong>Export settings</strong>
          <small>Saves a portable JSON file. Calendar links, local export paths, and URL credentials are never included.</small>
          <div className="transfer-checks">
            <label className="transfer-check">
              <input type="checkbox" checked={exportSettings}
                onChange={({ currentTarget }) => setExportSettings(currentTarget.checked)} />
              <span>Settings (preferences, appearance and reading)</span>
            </label>
            <label className="transfer-check">
              <input type="checkbox" checked={exportModes}
                onChange={({ currentTarget }) => setExportModes(currentTarget.checked)} />
              <span>Dictation modes</span>
            </label>
            <label className="transfer-check">
              <input type="checkbox" checked={exportWordList}
                onChange={({ currentTarget }) => setExportWordList(currentTarget.checked)} />
              <span>Word list (fixes and snippets)</span>
            </label>
          </div>
        </div>
        <button type="button" className="btn" disabled={busy || !canExport} onClick={() => void runExport({
          includeSettings: exportSettings,
          includeModes: exportModes,
          includeWordList: exportWordList,
          appearance: exportSettings ? { ...appearance } : null,
          reading: exportSettings ? { ...reading } : null,
        }, exportLabel(exportSettings, exportModes, exportWordList))}>
          <Download size={14} aria-hidden="true" /> Export…
        </button>
      </div>

      <div className="field">
        <div>
          <strong>Import settings</strong>
          <small>Choose a Monday export file, then pick which sections to import.</small>
        </div>
        <button type="button" className="btn" disabled={busy} onClick={() => void runPickImport()}>
          <Upload size={14} aria-hidden="true" /> Import…
        </button>
      </div>

      {status !== undefined && <p className="transfer-status" role="status">{status}</p>}
      {problem !== undefined && <p className="setting-problem" role="alert">{problem}</p>}

      <SettingsImportDialog
        preview={preview}
        scope="all"
        onClose={() => setPreview(null)}
        onImported={(result) => {
          applyImportedWindowPrefs(result, updateAppearance, updateReading);
          setStatus(formatImportSummary(result));
          if (result.warnings.length > 0) setProblem(result.warnings.join(" "));
        }}
      />
    </>
  );
}

/** Confirmation dialog showing what sections an export file holds and how to import them. */
export function SettingsImportDialog({ preview, scope, onClose, onImported }: {
  preview: SettingsImportPreview | null;
  scope: ImportScope;
  onClose: () => void;
  onImported: (result: SettingsImportResult) => void;
}) {
  return (
    <Dialog open={preview !== null} onOpenChange={(open) => {
      if (!open && preview !== null) {
        void api.cancelSettingsImport(preview.token);
        onClose();
      }
    }}>
      <DialogBackdrop className="backdrop" />
      {preview !== null && (
        <SettingsImportDialogBody
          key={preview.token}
          preview={preview}
          scope={scope}
          onClose={onClose}
          onImported={onImported}
        />
      )}
    </Dialog>
  );
}

function SettingsImportDialogBody({ preview, scope, onClose, onImported }: {
  preview: SettingsImportPreview;
  scope: ImportScope;
  onClose: () => void;
  onImported: (result: SettingsImportResult) => void;
}) {
  const showSettings = scope === "all" && (preview.hasSettings || preview.hasAppearance || preview.hasReading);
  const showModes = (scope === "all" || scope === "modes") && preview.modesCount !== null;
  const showWords = (scope === "all" || scope === "words") && preview.wordRulesCount !== null;

  const [includeSettings, setIncludeSettings] = useState(showSettings);
  const [includeModes, setIncludeModes] = useState(showModes);
  const [includeWordList, setIncludeWordList] = useState(showWords);
  const [modesStrategy, setModesStrategy] = useState<ImportStrategy>("merge");
  const [wordListStrategy, setWordListStrategy] = useState<ImportStrategy>("merge");
  const [fixPastMeetings, setFixPastMeetings] = useState(false);
  const [applying, setApplying] = useState(false);
  const [problem, setProblem] = useState<string>();

  function cancel() {
    if (applying) return;
    void api.cancelSettingsImport(preview.token);
    onClose();
  }

  async function apply() {
    setApplying(true);
    setProblem(undefined);
    try {
      const result = await api.applySettingsImport({
        token: preview.token,
        includeSettings,
        includeModes,
        includeWordList,
        modesStrategy,
        wordListStrategy,
        fixPastMeetings: includeWordList && (wordListStrategy === "replace" || fixPastMeetings),
      });
      onClose();
      onImported(result);
    } catch (error) {
      setProblem(String(error));
    } finally {
      setApplying(false);
    }
  }

  const anythingSelected = includeSettings || includeModes || includeWordList;
  const customModes = preview.customModesCount ?? 0;

  return (
    <DialogContent className="dialog small transfer-dialog" data-agent-hidden="">
      <DialogTitle>Import from {preview.fileName}</DialogTitle>
      <DialogDescription>
        {scope === "all" ? "Choose which sections from this file to import." : "Choose how to import from this file."}
      </DialogDescription>

      <div className="transfer-options">
        {showSettings && (
          <div className="transfer-option">
            <label className="transfer-check">
              <input type="checkbox" checked={includeSettings}
                onChange={({ currentTarget }) => setIncludeSettings(currentTarget.checked)} />
              <span>
                <strong>Settings</strong>
                <small>Updates your app preferences, appearance and reading settings. Local export folder and calendar settings stay unchanged.</small>
              </span>
            </label>
          </div>
        )}

        {showModes && (
          <div className="transfer-option">
            <label className="transfer-check">
              <input type="checkbox" checked={includeModes} disabled={scope === "modes"}
                onChange={({ currentTarget }) => setIncludeModes(currentTarget.checked)} />
              <span>
                <strong>Dictation modes</strong>
                <small>
                  {customModes === 0
                    ? "Everyday only in this file."
                    : `${customModes} custom ${customModes === 1 ? "mode" : "modes"} (plus Everyday) in this file.`}
                </small>
              </span>
            </label>
            {includeModes && (
              <div className="transfer-sub">
                <div className="seg" role="group" aria-label="How to import dictation modes">
                  <button type="button" aria-pressed={modesStrategy === "merge"}
                    onClick={() => setModesStrategy("merge")}>Merge</button>
                  <button type="button" aria-pressed={modesStrategy === "replace"}
                    onClick={() => setModesStrategy("replace")}>Replace</button>
                </div>
                <small>
                  {modesStrategy === "merge"
                    ? "Keeps Everyday and your existing modes, and adds new custom modes."
                    : "Replaces Everyday, your modes, and their app assignments."}
                </small>
              </div>
            )}
          </div>
        )}

        {showWords && (
          <div className="transfer-option">
            <label className="transfer-check">
              <input type="checkbox" checked={includeWordList} disabled={scope === "words"}
                onChange={({ currentTarget }) => setIncludeWordList(currentTarget.checked)} />
              <span>
                <strong>Word list</strong>
                <small>
                  {preview.wordRulesCount} {preview.wordRulesCount === 1 ? "rule" : "rules"} in this file.
                </small>
              </span>
            </label>
            {includeWordList && (
              <div className="transfer-sub">
                <div className="seg" role="group" aria-label="How to import word list">
                  <button type="button" aria-pressed={wordListStrategy === "merge"}
                    onClick={() => setWordListStrategy("merge")}>Merge</button>
                  <button type="button" aria-pressed={wordListStrategy === "replace"}
                    onClick={() => setWordListStrategy("replace")}>Replace</button>
                </div>
                <small>
                  {wordListStrategy === "merge"
                    ? "Keeps your existing rules and adds new phrases."
                    : "Replaces all of your current word fixes and snippets, and updates past meetings."}
                </small>
                {wordListStrategy === "merge" && (
                  <label className="transfer-check">
                    <input type="checkbox" checked={fixPastMeetings}
                      onChange={({ currentTarget }) => setFixPastMeetings(currentTarget.checked)} />
                    <span>Also apply word fixes to past meetings</span>
                  </label>
                )}
              </div>
            )}
          </div>
        )}
      </div>

      {problem !== undefined && <p className="setting-problem" role="alert">{problem}</p>}

      <div className="dialog-actions">
        <button type="button" className="btn" disabled={applying} onClick={cancel}>Cancel</button>
        <button type="button" className="btn primary" disabled={applying || !anythingSelected}
          onClick={() => void apply()}>
          {applying ? "Importing…" : "Import"}
        </button>
      </div>
    </DialogContent>
  );
}
