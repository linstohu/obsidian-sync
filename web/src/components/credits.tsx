import { useTranslation } from "react-i18next";
import { cn } from "@/lib/utils";

const REPOSITORY = "https://github.com/linstohu/obsync";

/** docs/06-admin-console.md §5: the one-line credit, only on quiet pages. */
export function Credits({ className }: { className?: string }) {
  const { t } = useTranslation();
  return (
    <p className={cn("text-center text-xs text-muted-foreground", className)}>
      {t("credits.designedBy")}
      <span aria-hidden="true"> · </span>
      <a
        href={REPOSITORY}
        target="_blank"
        rel="noopener noreferrer"
        className="underline-offset-4 hover:text-foreground hover:underline"
      >
        {t("app.name")}
      </a>
      <span aria-hidden="true"> · </span>
      {t("credits.builtWith")}
    </p>
  );
}
