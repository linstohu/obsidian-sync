import { createRootRoute, createRoute, createRouter, Outlet } from "@tanstack/react-router";
import { useTranslation } from "react-i18next";
import { LanguageSwitch } from "@/components/language-switch";

function Root() {
  return (
    <div className="min-h-svh bg-background text-foreground">
      <Outlet />
    </div>
  );
}

function Home() {
  const { t } = useTranslation();
  return (
    <main className="mx-auto flex max-w-md flex-col gap-4 p-8">
      <h1 className="font-heading text-2xl font-semibold">{t("app.name")}</h1>
      <LanguageSwitch />
    </main>
  );
}

function NotFound() {
  const { t } = useTranslation();
  return <main className="p-8 text-muted-foreground">{t("errors.not_found")}</main>;
}

const rootRoute = createRootRoute({ component: Root, notFoundComponent: NotFound });
const homeRoute = createRoute({ getParentRoute: () => rootRoute, path: "/", component: Home });

export const router = createRouter({
  routeTree: rootRoute.addChildren([homeRoute]),
  defaultPreload: "intent",
});

declare module "@tanstack/react-router" {
  interface Register {
    router: typeof router;
  }
}
