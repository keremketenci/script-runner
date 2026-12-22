import { useState } from "react";
import { Loader2, RefreshCw, Settings as SettingsIcon } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useAppUpdate } from "@/components/AppUpdate";
import { Button } from "@/shadcn/ui/button";
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
} from "@/shadcn/ui/sheet";
import { Switch } from "@/shadcn/ui/switch";
import { useSettings } from "@/settings/SettingsContext";
import { LANGUAGES, LANGUAGE_NAMES, STARTUP_MODES, THEMES } from "@/lib/settings";

export function SettingsPanel() {
  const { t } = useTranslation();
  const { settings, updateSettings } = useSettings();
  const [open, setOpen] = useState(false);

  return (
    <>
      <Button
        variant="ghost"
        size="icon"
        // 44px is the recommended minimum touch target size
        className="size-11"
        aria-label={t("settings.title")}
        onClick={() => setOpen(true)}
      >
        <SettingsIcon className="size-5" />
      </Button>

      <Sheet open={open} onOpenChange={setOpen}>
        <SheetContent
          side="right"
          className="pt-[env(safe-area-inset-top)] pr-[env(safe-area-inset-right)] pb-[env(safe-area-inset-bottom)]"
        >
          <SheetHeader>
            <SheetTitle>{t("settings.title")}</SheetTitle>
            <SheetDescription>{t("settings.description")}</SheetDescription>
          </SheetHeader>

          <div className="space-y-6 overflow-y-auto p-4">
            <section className="space-y-2">
              <h3 className="text-sm font-medium">{t("settings.language")}</h3>
              <div className="grid grid-cols-[repeat(auto-fit,minmax(6.5rem,1fr))] gap-2">
                {LANGUAGES.map((language) => (
                  <Button
                    key={language}
                    className="h-11"
                    variant={settings.language === language ? "default" : "outline"}
                    onClick={() => updateSettings({ language })}
                  >
                    {LANGUAGE_NAMES[language]}
                  </Button>
                ))}
              </div>
            </section>

            <section className="space-y-2">
              <h3 className="text-sm font-medium">{t("settings.theme")}</h3>
              <div className="grid grid-cols-[repeat(auto-fit,minmax(6.5rem,1fr))] gap-2">
                {THEMES.map((theme) => (
                  <Button
                    key={theme}
                    className="h-11"
                    variant={settings.theme === theme ? "default" : "outline"}
                    onClick={() => updateSettings({ theme })}
                  >
                    {t(`theme.${theme}`)}
                  </Button>
                ))}
              </div>
            </section>

            <section className="space-y-2">
              <h3 className="text-sm font-medium">{t("settings.startup")}</h3>
              <div className="grid grid-cols-[repeat(auto-fit,minmax(9rem,1fr))] gap-2">
                {STARTUP_MODES.map((startup) => (
                  <Button
                    key={startup}
                    className="h-11"
                    variant={settings.startup === startup ? "default" : "outline"}
                    onClick={() => updateSettings({ startup })}
                  >
                    {t(`startup.${startup}`)}
                  </Button>
                ))}
              </div>
            </section>

            <UpdateSettings />
          </div>
        </SheetContent>
      </Sheet>
    </>
  );
}

/** Version, the start-up update check and "check now". Hidden without in-app updates. */
function UpdateSettings() {
  const { t } = useTranslation();
  const { settings, updateSettings } = useSettings();
  const { info, status, update, error, check } = useAppUpdate();
  if (!info) return null;
  const checking = status === "checking";

  return (
    <section className="space-y-2">
      <h3 className="text-sm font-medium">{t("appUpdate.title")}</h3>
      <p className="text-sm text-muted-foreground">
        {t("appUpdate.version", { version: info.version })}
        {info.portableDir && ` · ${t("appUpdate.portable")}`}
      </p>
      {info.portableDir && (
        <p className="break-all text-xs text-muted-foreground">
          {t("appUpdate.portableData", { dir: info.portableDir })}
        </p>
      )}
      <label className="flex min-h-11 items-center gap-2 text-sm">
        <Switch
          checked={settings.checkUpdates}
          onCheckedChange={(checkUpdates) => updateSettings({ checkUpdates })}
        />
        {t("appUpdate.atStart")}
      </label>
      <p className="text-xs text-muted-foreground">{t("appUpdate.privacy")}</p>
      <div className="flex flex-wrap items-center gap-2">
        <Button
          className="h-11"
          variant="outline"
          disabled={checking || status === "installing"}
          onClick={() => void check()}
        >
          {checking ? (
            <Loader2 className="size-4 animate-spin" />
          ) : (
            <RefreshCw className="size-4" />
          )}
          {t("appUpdate.checkNow")}
        </Button>
        {status === "none" && (
          <span className="text-xs text-muted-foreground">{t("appUpdate.upToDate")}</span>
        )}
        {status === "available" && update && (
          <span className="text-xs font-medium">
            {t("appUpdate.found", { version: update.version })}
          </span>
        )}
      </div>
      {status === "error" && (
        <p className="text-xs text-destructive">
          {t(update ? "appUpdate.installFailed" : "appUpdate.checkFailed")}
          <span className="block break-all text-muted-foreground">{error}</span>
        </p>
      )}
    </section>
  );
}
