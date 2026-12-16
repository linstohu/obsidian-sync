import type { QueryClient } from "@tanstack/react-query";
import {
  createRootRouteWithContext,
  createRoute,
  createRouter,
  Outlet,
  redirect,
} from "@tanstack/react-router";
import { useTranslation } from "react-i18next";
import { onSessionError } from "@/api/client";
import { ReauthProvider } from "@/auth/reauth";
import { loadMe, meQuery } from "@/auth/session";
import { Toaster } from "@/components/ui/sonner";
import { TooltipProvider } from "@/components/ui/tooltip";
import { AccountPage } from "@/pages/account";
import { AdminsPage } from "@/pages/admins";
import { AuditPage, validateAuditSearch } from "@/pages/audit";
import { DeviceDetailPage } from "@/pages/device-detail";
import { NewDevicePage } from "@/pages/device-new";
import { DevicesPage, validateDeviceSearch } from "@/pages/devices";
import { LoginPage, safeRedirect } from "@/pages/login";
import { OverviewPage } from "@/pages/overview";
import { ForcedPasswordPage } from "@/pages/password";
import { SecurityPage } from "@/pages/security";
import { SystemPage } from "@/pages/system";
import { UserDetailPage } from "@/pages/user-detail";
import { UsersPage } from "@/pages/users";
import { VaultDetailPage } from "@/pages/vault-detail";
import { VaultsPage } from "@/pages/vaults";
import { queryClient } from "./query";
import { Shell } from "./shell";

function Root() {
  return (
    <TooltipProvider>
      <ReauthProvider>
        <Outlet />
      </ReauthProvider>
      <Toaster position="top-center" richColors />
    </TooltipProvider>
  );
}

function NotFound() {
  const { t } = useTranslation();
  return <p className="p-8 text-muted-foreground">{t("errors.not_found")}</p>;
}

const rootRoute = createRootRouteWithContext<{ queryClient: QueryClient }>()({
  component: Root,
  notFoundComponent: NotFound,
});

const loginRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/login",
  validateSearch: (search: Record<string, unknown>): { redirect?: string } =>
    typeof search.redirect === "string" ? { redirect: search.redirect } : {},
  beforeLoad: async ({ context, search }) => {
    const me = await loadMe(context.queryClient);
    if (me)
      throw redirect({ to: me.must_change_password ? "/password" : safeRedirect(search.redirect) });
  },
  component: function Login() {
    return <LoginPage redirect={loginRoute.useSearch().redirect} />;
  },
});

const passwordRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: "/password",
  beforeLoad: async ({ context }) => {
    const me = await loadMe(context.queryClient);
    if (!me) throw redirect({ to: "/login", search: {} });
    if (!me.must_change_password) throw redirect({ to: "/" });
  },
  component: ForcedPasswordPage,
});

/** Everything behind a session; administrators with a generated password are sent to change it. */
const appRoute = createRoute({
  getParentRoute: () => rootRoute,
  id: "app",
  beforeLoad: async ({ context, location }) => {
    const me = await loadMe(context.queryClient);
    if (!me) throw redirect({ to: "/login", search: { redirect: location.href } });
    if (me.must_change_password) throw redirect({ to: "/password" });
  },
  component: Shell,
});

const homeRoute = createRoute({
  getParentRoute: () => appRoute,
  path: "/",
  component: OverviewPage,
});
const usersRoute = createRoute({
  getParentRoute: () => appRoute,
  path: "/users",
  component: UsersPage,
});
const userRoute = createRoute({
  getParentRoute: () => appRoute,
  path: "/users/$userId",
  component: function User() {
    return <UserDetailPage userId={userRoute.useParams().userId} />;
  },
});
const vaultsRoute = createRoute({
  getParentRoute: () => appRoute,
  path: "/vaults",
  // Filters live in the URL so that reloads and shared links keep them.
  validateSearch: (search: Record<string, unknown>): { user?: string } =>
    typeof search.user === "string" ? { user: search.user } : {},
  component: function Vaults() {
    return <VaultsPage userId={vaultsRoute.useSearch().user} />;
  },
});
const vaultRoute = createRoute({
  getParentRoute: () => appRoute,
  path: "/vaults/$vaultId",
  component: function Vault() {
    return <VaultDetailPage vaultId={vaultRoute.useParams().vaultId} />;
  },
});
const devicesRoute = createRoute({
  getParentRoute: () => appRoute,
  path: "/devices",
  validateSearch: validateDeviceSearch,
  component: function Devices() {
    return <DevicesPage search={devicesRoute.useSearch()} />;
  },
});
const newDeviceRoute = createRoute({
  getParentRoute: () => appRoute,
  path: "/devices/new",
  validateSearch: (search: Record<string, unknown>): { vault?: string } =>
    typeof search.vault === "string" ? { vault: search.vault } : {},
  component: function NewDevice() {
    return <NewDevicePage vaultId={newDeviceRoute.useSearch().vault} />;
  },
});
const deviceRoute = createRoute({
  getParentRoute: () => appRoute,
  path: "/devices/$deviceId",
  component: function Device() {
    return <DeviceDetailPage deviceId={deviceRoute.useParams().deviceId} />;
  },
});
const securityRoute = createRoute({
  getParentRoute: () => appRoute,
  path: "/security",
  component: SecurityPage,
});
const auditRoute = createRoute({
  getParentRoute: () => appRoute,
  path: "/audit",
  validateSearch: validateAuditSearch,
  component: function Audit() {
    return <AuditPage search={auditRoute.useSearch()} />;
  },
});
const adminsRoute = createRoute({
  getParentRoute: () => appRoute,
  path: "/settings/admins",
  component: AdminsPage,
});
const systemRoute = createRoute({
  getParentRoute: () => appRoute,
  path: "/settings/system",
  component: SystemPage,
});
const accountRoute = createRoute({
  getParentRoute: () => appRoute,
  path: "/settings/account",
  component: AccountPage,
});

export const router = createRouter({
  routeTree: rootRoute.addChildren([
    loginRoute,
    passwordRoute,
    appRoute.addChildren([
      homeRoute,
      usersRoute,
      userRoute,
      vaultsRoute,
      vaultRoute,
      devicesRoute,
      newDeviceRoute,
      deviceRoute,
      securityRoute,
      auditRoute,
      accountRoute,
      adminsRoute,
      systemRoute,
    ]),
  ]),
  context: { queryClient },
  defaultPreload: "intent",
  defaultPreloadStaleTime: 0,
});

// A request outside the router's checks found the session gone or the
// password change pending: go where the router would have sent us.
onSessionError((error) => {
  const here = router.state.location;
  if (error.code === "unauthenticated") {
    queryClient.clear();
    queryClient.setQueryData(meQuery.queryKey, null);
    if (here.pathname !== "/login") {
      void router.navigate({ to: "/login", search: { redirect: here.href } });
    }
  } else if (error.code === "password_change_required" && here.pathname !== "/password") {
    void queryClient.invalidateQueries({ queryKey: meQuery.queryKey });
    void router.navigate({ to: "/password" });
  }
});

declare module "@tanstack/react-router" {
  interface Register {
    router: typeof router;
  }
}
