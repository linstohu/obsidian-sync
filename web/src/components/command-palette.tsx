import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import {
  LanguagesIcon,
  LayoutDashboardIcon,
  LibraryIcon,
  LogOutIcon,
  MonitorIcon,
  MonitorSmartphoneIcon,
  MoonIcon,
  PlusIcon,
  ScrollTextIcon,
  SearchIcon,
  ServerIcon,
  ShieldAlertIcon,
  ShieldIcon,
  SunIcon,
  UserCogIcon,
  UserIcon,
  UsersIcon,
} from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { api, call } from "@/api/client";
import { usersBriefQuery } from "@/api/queries";
import { logout } from "@/auth/session";
import { Button } from "@/components/ui/button";
import {
  CommandDialog,
  CommandEmpty,
  CommandGroup,
  CommandHint,
  CommandInput,
  CommandItem,
  CommandList,
} from "@/components/ui/command";
import { setLanguage } from "@/i18n";
import { LANGUAGES } from "@/i18n/resources";
import { setTheme, type Theme } from "@/lib/theme";
import { CreateVaultDialog } from "@/pages/vaults";

/** "⌘K" on Apple systems, "Ctrl K" elsewhere. */
export function shortcutLabel(platform: string): string {
  return /mac|iphone|ipad/i.test(platform) ? "⌘K" : "Ctrl K";
}

/** Ctrl+K / ⌘K, but not with other modifiers. */
export function isPaletteShortcut(event: {
  key: string;
  metaKey: boolean;
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
}): boolean {
  return (
    event.key.toLowerCase() === "k" &&
    (event.metaKey || event.ctrlKey) &&
    !event.altKey &&
    !event.shiftKey
  );
}

const platform =
  (navigator as Navigator & { userAgentData?: { platform?: string } }).userAgentData?.platform ??
  navigator.platform ??
  "";

/** docs/06 §1.7: search any object and go there, or run an action. */
export function CommandPalette() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const [open, setOpen] = useState(false);
  const [creatingVault, setCreatingVault] = useState(false);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (isPaletteShortcut(event)) {
        event.preventDefault();
        setOpen((was) => !was);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // Objects are fetched only while the palette is open.
  const users = useQuery({ ...usersBriefQuery, enabled: open });
  const vaults = useQuery({
    queryKey: ["vaults", "palette"],
    queryFn: () => call(api.GET("/api/vaults", { params: { query: { limit: 200 } } })),
    enabled: open,
  });
  const devices = useQuery({
    queryKey: ["devices", "palette"],
    queryFn: () => call(api.GET("/api/devices", { params: { query: { limit: 200 } } })),
    enabled: open,
  });
  const single = (users.data?.items.length ?? 0) <= 1;

  /** Closes the palette, then runs `action`. */
  const run = (action: () => unknown) => () => {
    setOpen(false);
    void action();
  };

  const item = (
    key: string,
    icon: ReactNode,
    label: string,
    action: () => unknown,
    hint?: string,
  ) => (
    <CommandItem
      key={key}
      value={key}
      keywords={[label, ...(hint ? [hint] : [])]}
      onSelect={run(action)}
    >
      {icon}
      <span className="truncate">{label}</span>
      {hint && <CommandHint>{hint}</CommandHint>}
    </CommandItem>
  );

  const themes: [Theme, ReactNode][] = [
    ["light", <SunIcon key="light" />],
    ["dark", <MoonIcon key="dark" />],
    ["system", <MonitorIcon key="system" />],
  ];

  return (
    <>
      <Button
        variant="outline"
        size="sm"
        className="ml-auto gap-2 text-muted-foreground"
        onClick={() => setOpen(true)}
        aria-keyshortcuts="Control+K Meta+K"
      >
        <SearchIcon />
        <span className="hidden sm:inline">{t("palette.open")}</span>
        <span className="sr-only sm:hidden">{t("palette.open")}</span>
        <kbd className="hidden rounded border bg-muted px-1.5 font-mono text-xs text-foreground sm:inline">
          {shortcutLabel(platform)}
        </kbd>
      </Button>
      <CommandDialog
        open={open}
        onOpenChange={setOpen}
        title={t("palette.title")}
        description={t("palette.description")}
        label={t("palette.title")}
      >
        <CommandInput placeholder={t("palette.placeholder")} />
        <CommandList>
          <CommandEmpty>{t("palette.empty")}</CommandEmpty>
          <CommandGroup heading={t("palette.pages")}>
            {item("page:/", <LayoutDashboardIcon />, t("nav.overview"), () =>
              navigate({ to: "/" }),
            )}
            {!single &&
              item("page:/users", <UsersIcon />, t("nav.users"), () => navigate({ to: "/users" }))}
            {item("page:/vaults", <LibraryIcon />, t("nav.vaults"), () =>
              navigate({ to: "/vaults", search: {} }),
            )}
            {item("page:/devices", <MonitorSmartphoneIcon />, t("nav.devices"), () =>
              navigate({ to: "/devices", search: {} }),
            )}
            {item("page:/security", <ShieldAlertIcon />, t("nav.security"), () =>
              navigate({ to: "/security" }),
            )}
            {item("page:/audit", <ScrollTextIcon />, t("nav.audit"), () =>
              navigate({ to: "/audit", search: {} }),
            )}
            {item("page:/settings/account", <UserCogIcon />, t("nav.account"), () =>
              navigate({ to: "/settings/account" }),
            )}
            {item("page:/settings/admins", <ShieldIcon />, t("nav.admins"), () =>
              navigate({ to: "/settings/admins" }),
            )}
            {item("page:/settings/system", <ServerIcon />, t("nav.system"), () =>
              navigate({ to: "/settings/system" }),
            )}
          </CommandGroup>
          <CommandGroup heading={t("palette.actions")}>
            {item("action:new-vault", <PlusIcon />, t("vaults.create"), () =>
              setCreatingVault(true),
            )}
            {item("action:new-device", <PlusIcon />, t("devices.add"), () =>
              navigate({ to: "/devices/new", search: {} }),
            )}
            {themes.map(([theme, icon]) =>
              item(
                `action:theme:${theme}`,
                icon,
                `${t("theme.label")}: ${t(`theme.${theme}`)}`,
                () => setTheme(theme),
              ),
            )}
            {LANGUAGES.map((language) =>
              item(
                `action:language:${language}`,
                <LanguagesIcon />,
                `${t("language.label")}: ${t(`language.${language}`)}`,
                () => setLanguage(language),
              ),
            )}
            {item("action:sign-out", <LogOutIcon />, t("nav.signOut"), async () => {
              await logout(queryClient).catch(() => undefined);
              await navigate({ to: "/login", search: {} });
            })}
          </CommandGroup>
          {(vaults.data?.items.length ?? 0) > 0 && (
            <CommandGroup heading={t("nav.vaults")}>
              {vaults.data?.items.map((vault) =>
                item(
                  `vault:${vault.id}`,
                  <LibraryIcon />,
                  vault.name,
                  () => navigate({ to: "/vaults/$vaultId", params: { vaultId: vault.id } }),
                  single ? undefined : vault.user_name,
                ),
              )}
            </CommandGroup>
          )}
          {(devices.data?.items.length ?? 0) > 0 && (
            <CommandGroup heading={t("nav.devices")}>
              {devices.data?.items.map((device) =>
                item(
                  `device:${device.id}`,
                  <MonitorSmartphoneIcon />,
                  device.name,
                  () => navigate({ to: "/devices/$deviceId", params: { deviceId: device.id } }),
                  `${device.login} · ${device.vault_name}`,
                ),
              )}
            </CommandGroup>
          )}
          {!single && (users.data?.items.length ?? 0) > 0 && (
            <CommandGroup heading={t("nav.users")}>
              {users.data?.items.map((user) =>
                item(`user:${user.id}`, <UserIcon />, user.name, () =>
                  navigate({ to: "/users/$userId", params: { userId: user.id } }),
                ),
              )}
            </CommandGroup>
          )}
        </CommandList>
      </CommandDialog>
      <CreateVaultDialog open={creatingVault} onOpenChange={setCreatingVault} />
    </>
  );
}
