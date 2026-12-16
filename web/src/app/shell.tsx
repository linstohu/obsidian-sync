import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, Outlet, useNavigate } from "@tanstack/react-router";
import {
  ChevronsUpDownIcon,
  LanguagesIcon,
  LayoutDashboardIcon,
  LibraryIcon,
  LogOutIcon,
  type LucideIcon,
  MonitorSmartphoneIcon,
  ScrollTextIcon,
  ServerIcon,
  ShieldAlertIcon,
  ShieldIcon,
  TriangleAlertIcon,
  UserCogIcon,
  UsersIcon,
} from "lucide-react";
import { useEffect } from "react";
import { useTranslation } from "react-i18next";
import { overviewQuery } from "@/api/queries";
import { logout, meQuery } from "@/auth/session";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import {
  Sidebar,
  SidebarContent,
  SidebarFooter,
  SidebarGroup,
  SidebarGroupContent,
  SidebarGroupLabel,
  SidebarHeader,
  SidebarInset,
  SidebarMenu,
  SidebarMenuButton,
  SidebarMenuItem,
  SidebarProvider,
  SidebarTrigger,
} from "@/components/ui/sidebar";
import { startEventStream, useStreamStatus } from "@/events/stream";
import { setLanguage } from "@/i18n";
import { LANGUAGES, type Language } from "@/i18n/resources";
import { useUsersBrief } from "@/pages/vaults";

type NavItem = {
  to:
    | "/"
    | "/users"
    | "/vaults"
    | "/security"
    | "/devices"
    | "/audit"
    | "/settings/account"
    | "/settings/admins"
    | "/settings/system";
  label: string;
  icon: LucideIcon;
};

function NavGroup({ label, items }: { label?: string; items: NavItem[] }) {
  return (
    <SidebarGroup>
      {label && <SidebarGroupLabel>{label}</SidebarGroupLabel>}
      <SidebarGroupContent>
        <SidebarMenu>
          {items.map((item) => (
            <SidebarMenuItem key={item.to}>
              <Link to={item.to} activeOptions={{ exact: item.to === "/" }}>
                {({ isActive }) => (
                  <SidebarMenuButton isActive={isActive} tooltip={item.label}>
                    <item.icon />
                    <span>{item.label}</span>
                  </SidebarMenuButton>
                )}
              </Link>
            </SidebarMenuItem>
          ))}
        </SidebarMenu>
      </SidebarGroupContent>
    </SidebarGroup>
  );
}

function AccountMenu() {
  const { t, i18n } = useTranslation();
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const me = useQuery(meQuery).data;
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <SidebarMenuButton size="lg" aria-label={t("nav.menu")}>
          <div className="flex size-8 items-center justify-center rounded-md bg-sidebar-primary text-sm font-semibold text-sidebar-primary-foreground uppercase">
            {me?.username.slice(0, 1)}
          </div>
          <span className="truncate font-medium">{me?.username}</span>
          <ChevronsUpDownIcon className="ml-auto" />
        </SidebarMenuButton>
      </DropdownMenuTrigger>
      <DropdownMenuContent side="top" align="start" className="w-56">
        <DropdownMenuLabel>{me?.username}</DropdownMenuLabel>
        <DropdownMenuSeparator />
        <DropdownMenuItem asChild>
          <Link to="/settings/account">
            <UserCogIcon />
            {t("nav.account")}
          </Link>
        </DropdownMenuItem>
        <DropdownMenuSub>
          <DropdownMenuSubTrigger>
            <LanguagesIcon />
            {t("language.label")}
          </DropdownMenuSubTrigger>
          <DropdownMenuSubContent>
            <DropdownMenuRadioGroup
              value={i18n.language}
              onValueChange={(value) => setLanguage(value as Language)}
            >
              {LANGUAGES.map((language) => (
                <DropdownMenuRadioItem key={language} value={language}>
                  {t(`language.${language}`)}
                </DropdownMenuRadioItem>
              ))}
            </DropdownMenuRadioGroup>
          </DropdownMenuSubContent>
        </DropdownMenuSub>
        <DropdownMenuSeparator />
        <DropdownMenuItem
          onSelect={async () => {
            await logout(queryClient).catch(() => undefined);
            await navigate({ to: "/login", search: {} });
          }}
        >
          <LogOutIcon />
          {t("nav.signOut")}
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

/** Keeps the event stream open; sends the console to sign-in if the session ended. */
function useLiveUpdates() {
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  useEffect(
    () =>
      startEventStream(queryClient, async () => {
        const me = await queryClient
          .fetchQuery({ ...meQuery, staleTime: 0 })
          .catch(() => undefined);
        if (me === null) {
          queryClient.clear();
          queryClient.setQueryData(meQuery.queryKey, null);
          await navigate({ to: "/login", search: { redirect: window.location.pathname } });
          return false;
        }
        return true;
      }),
    [queryClient, navigate],
  );
}

/** Problems that affect everything, above every page (docs/06 §3.5). */
function Banners() {
  const { t } = useTranslation();
  const stream = useStreamStatus();
  const overview = useQuery(overviewQuery).data;
  return (
    <>
      {overview?.health.couchdb === "unavailable" && (
        <div
          role="alert"
          className="flex items-center gap-2 bg-destructive px-4 py-2 text-sm text-white"
        >
          <TriangleAlertIcon className="size-4 shrink-0" />
          {t("banner.couchdb")}
        </div>
      )}
      {overview?.health.couchdb !== "unavailable" && overview?.breaker.state === "open" && (
        <div
          role="alert"
          className="flex items-center gap-2 bg-amber-500 px-4 py-2 text-sm text-black"
        >
          <TriangleAlertIcon className="size-4 shrink-0" />
          {t("banner.breaker")}
        </div>
      )}
      {stream === "reconnecting" && (
        <div role="status" className="bg-muted px-4 py-1.5 text-xs text-muted-foreground">
          {t("stream.reconnecting")}
        </div>
      )}
    </>
  );
}

export function Shell() {
  const { t } = useTranslation();
  const users = useUsersBrief();
  useLiveUpdates();
  return (
    <SidebarProvider>
      <Sidebar collapsible="icon">
        <SidebarHeader>
          <div className="flex h-8 items-center gap-2 px-2 font-heading text-lg font-semibold group-data-[collapsible=icon]:hidden">
            {t("app.name")}
          </div>
        </SidebarHeader>
        <SidebarContent>
          <NavGroup
            items={[
              { to: "/", label: t("nav.overview"), icon: LayoutDashboardIcon },
              // docs/06 §2: with a single user the user level is folded away.
              ...(users.single
                ? []
                : [{ to: "/users" as const, label: t("nav.users"), icon: UsersIcon }]),
              { to: "/vaults", label: t("nav.vaults"), icon: LibraryIcon },
              { to: "/devices", label: t("nav.devices"), icon: MonitorSmartphoneIcon },
              { to: "/security", label: t("nav.security"), icon: ShieldAlertIcon },
              { to: "/audit", label: t("nav.audit"), icon: ScrollTextIcon },
            ]}
          />
          <NavGroup
            label={t("nav.settings")}
            items={[
              { to: "/settings/account", label: t("nav.account"), icon: UserCogIcon },
              { to: "/settings/admins", label: t("nav.admins"), icon: ShieldIcon },
              { to: "/settings/system", label: t("nav.system"), icon: ServerIcon },
            ]}
          />
        </SidebarContent>
        <SidebarFooter>
          <SidebarMenu>
            <SidebarMenuItem>
              <AccountMenu />
            </SidebarMenuItem>
          </SidebarMenu>
        </SidebarFooter>
      </Sidebar>
      <SidebarInset>
        <Banners />
        <header className="flex h-12 items-center gap-2 border-b px-4">
          <SidebarTrigger aria-label={t("nav.toggle")} />
        </header>
        <div className="mx-auto w-full max-w-6xl p-4 md:p-8">
          <Outlet />
        </div>
      </SidebarInset>
    </SidebarProvider>
  );
}
