import { useQuery } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { meQuery } from "@/auth/session";
import { PageHeader } from "@/components/page-header";

/** Replaced by the overview in the next step. */
export function HomePage() {
  const { t } = useTranslation();
  const me = useQuery(meQuery).data;
  return <PageHeader title={t("home.welcome", { username: me?.username ?? "" })} />;
}
