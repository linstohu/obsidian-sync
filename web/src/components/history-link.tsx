import { Link } from "@tanstack/react-router";
import { HistoryIcon } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";

/** Opens the audit timeline filtered to one item. */
export function HistoryLink({ kind, id }: { kind: "user" | "vault" | "device"; id: string }) {
  const { t } = useTranslation();
  return (
    <Button asChild variant="outline">
      <Link to="/audit" search={{ target_kind: kind, target_id: id, period: "all" }}>
        <HistoryIcon />
        {t("audit.viewHistory")}
      </Link>
    </Button>
  );
}
