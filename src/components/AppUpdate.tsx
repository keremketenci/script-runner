import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { Channel, invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { relaunch } from "@tauri-apps/plugin-process";
import { check, type DownloadEvent, type Update } from "@tauri-apps/plugin-updater";
import { Download, Loader2, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Button } from "@/shadcn/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/shadcn/ui/dialog";
import { useSettings } from "@/settings/SettingsContext";

// Mirrors UpdateInfo in src-tauri/src/update.rs
interface UpdateInfo {
  name: string;
  version: string;
  /** This copy can update itself; otherwise new versions are a download link. */
  selfUpdate: boolean;
  releasesUrl: string;
  /** Data folder of the portable build, null for other copies. */
  portableDir: string | null;
}

/** Why the portable build cannot replace itself with an update; text keys below "appUpdate". */
type PortableProblem = "noPortableFile" | "folderNotWritable";

type UpdateStatus = "idle" | "checking" | "none" | "available" | "installing" | "error";

interface AppUpdate {
  /** null = no in-app updates here (phone, or not set up in tauri.conf.json). */
  info: UpdateInfo | null;
  status: UpdateStatus;
  update: Update | null;
  /** Set when this portable copy can only offer the update as a download link. */
  problem: PortableProblem | null;
  error: string | null;
  /** Download progress 0..1 while installing (null when the size is unknown). */
  progress: number | null;
  check: () => Promise<void>;
  /** Downloads and installs; asks first when that would stop a running script. */
  install: () => Promise<void>;
  openReleasePage: () => void;
  dismissed: boolean;
  dismiss: () => void;
}

const AppUpdateContext = createContext<AppUpdate | null>(null);

/** Downloads an update and returns the step that installs it and starts the new version. */
async function download(
  update: Update,
  portable: boolean,
  onEvent: (event: DownloadEvent) => void,
): Promise<() => Promise<void>> {
  if (portable) {
    // The updater would run setup.exe, so src-tauri/src/portable_update.rs replaces the exe
    const rid = await invoke<number>("download_portable_update", {
      rid: update.rid,
      onEvent: new Channel(onEvent),
    });
    return () => invoke("install_portable_update", { rid });
  }
  await update.download(onEvent);
  return async () => {
    await update.install();
    // Windows closes the app for the installer; elsewhere start the new version
    await relaunch();
  };
}

/**
 * App updates from the GitHub releases (signed `latest.json`). Checked once at start unless
 * turned off in the settings; installing always needs a click. Copies that cannot update
 * themselves (.deb / .rpm) get a link to the release page instead.
 * Installing closes the app, so a running script is only stopped after a confirmation.
 */
export function AppUpdateProvider({ children }: { children: ReactNode }) {
  const { t } = useTranslation();
  const { settings } = useSettings();
  const [info, setInfo] = useState<UpdateInfo | null>(null);
  const [status, setStatus] = useState<UpdateStatus>("idle");
  const [update, setUpdate] = useState<Update | null>(null);
  const [problem, setProblem] = useState<PortableProblem | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [progress, setProgress] = useState<number | null>(null);
  const [dismissed, setDismissed] = useState(false);
  const started = useRef(false);
  // The update that is already downloaded, so a confirmation does not download it again
  const downloaded = useRef<{ update: Update; install: () => Promise<void> } | null>(null);
  // Asking whether a running script may be stopped for the update
  const [confirmStop, setConfirmStop] = useState(false);

  useEffect(() => {
    invoke<UpdateInfo | null>("update_info").then(setInfo, () => {});
  }, []);

  const runCheck = useCallback(async () => {
    setStatus("checking");
    setError(null);
    try {
      const found = await check();
      setProblem(
        found && info?.portableDir
          ? await invoke<PortableProblem | null>("portable_update_problem", { rid: found.rid })
          : null,
      );
      setUpdate(found);
      setStatus(found ? "available" : "none");
      setDismissed(false);
    } catch (e) {
      // An error without an update means that the check failed, not the installation
      setUpdate(null);
      setError(String(e));
      setStatus("error");
    }
  }, [info]);

  // Once per start; not in dev, where the version is not a release
  useEffect(() => {
    if (!info || started.current || !settings.checkUpdates || import.meta.env.DEV) return;
    started.current = true;
    void runCheck();
  }, [info, settings.checkUpdates, runCheck]);

  const openReleasePage = useCallback(() => {
    if (info && update) void openUrl(`${info.releasesUrl}/tag/v${update.version}`);
  }, [info, update]);

  const install = useCallback(
    async (stopScript = false) => {
      if (!update) return;
      if (!info?.selfUpdate || problem) {
        openReleasePage();
        return;
      }
      setConfirmStop(false);
      setStatus("installing");
      setProgress(null);
      try {
        if (downloaded.current?.update !== update) {
          let total = 0;
          let done = 0;
          const installUpdate = await download(update, !!info.portableDir, (event) => {
            if (event.event === "Started") total = event.data.contentLength ?? 0;
            if (event.event === "Progress") {
              done += event.data.chunkLength;
              setProgress(total > 0 ? Math.min(1, done / total) : null);
            }
          });
          downloaded.current = { update, install: installUpdate };
        }
        // Installing closes the app, which would cut off a running script without warning
        if (!stopScript && (await invoke<boolean>("session_running"))) {
          setStatus("available");
          setConfirmStop(true);
          return;
        }
        await invoke("stop_before_update");
        // Installing uses up the downloaded file; a retry downloads it again
        const { install: installUpdate } = downloaded.current;
        downloaded.current = null;
        await installUpdate();
      } catch (e) {
        setError(String(e));
        setStatus("error");
      }
    },
    [update, info, problem, openReleasePage],
  );

  return (
    <AppUpdateContext.Provider
      value={{
        info,
        status,
        update,
        problem,
        error,
        progress,
        check: runCheck,
        install: () => install(),
        openReleasePage,
        dismissed,
        dismiss: () => setDismissed(true),
      }}
    >
      {children}

      <Dialog open={confirmStop} onOpenChange={setConfirmStop}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>{t("appUpdate.stopTitle")}</DialogTitle>
            <DialogDescription>{t("appUpdate.stopText")}</DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button variant="outline" onClick={() => setConfirmStop(false)}>
              {t("common.cancel")}
            </Button>
            <Button variant="destructive" onClick={() => void install(true)}>
              {t("appUpdate.stopConfirm")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </AppUpdateContext.Provider>
  );
}

export function useAppUpdate(): AppUpdate {
  const ctx = useContext(AppUpdateContext);
  if (!ctx) throw new Error("useAppUpdate must be used inside AppUpdateProvider");
  return ctx;
}

/** Banner under the header when a new version is available. */
export function AppUpdateBanner() {
  const { t } = useTranslation();
  const {
    info,
    status,
    update,
    problem,
    progress,
    install,
    openReleasePage,
    dismissed,
    dismiss,
    error,
  } = useAppUpdate();
  const installing = status === "installing";
  const failed = status === "error";
  if (!info || !update || dismissed || !(status === "available" || installing || failed)) {
    return null;
  }

  return (
    <div className="mx-4 mb-4 flex flex-wrap items-center gap-3 rounded-md border border-primary/40 bg-primary/5 px-4 py-2 text-sm">
      <Download className="size-4 shrink-0 text-primary" />
      <span className="font-medium">
        {t("appUpdate.available", {
          app: info.name,
          version: update.version,
          current: info.version,
        })}
      </span>
      {problem && <span className="text-muted-foreground">{t(`appUpdate.${problem}`)}</span>}
      {failed && (
        <span className="text-destructive" title={error ?? undefined}>
          {t("appUpdate.installFailed")}
        </span>
      )}
      <div className="ml-auto flex items-center gap-2">
        <Button variant="ghost" size="sm" onClick={openReleasePage}>
          {t("appUpdate.notes")}
        </Button>
        <Button size="sm" disabled={installing} onClick={() => void install()}>
          {installing && <Loader2 className="size-4 animate-spin" />}
          {installing
            ? progress !== null
              ? t("appUpdate.downloading", { percent: Math.round(progress * 100) })
              : t("appUpdate.installing")
            : info.selfUpdate && !problem
              ? t("appUpdate.install")
              : t("appUpdate.download")}
        </Button>
        {!installing && (
          <Button
            variant="ghost"
            size="icon-sm"
            aria-label={t("appUpdate.later")}
            onClick={dismiss}
          >
            <X className="size-4" />
          </Button>
        )}
      </div>
    </div>
  );
}
