import { CircleAlertIcon } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { errorMessage } from "@/i18n";

/** A localised error, or nothing when there is none. */
export function ErrorAlert({ error }: { error: unknown }) {
  useTranslation(); // re-render on language change
  if (!error) return null;
  return (
    <Alert variant="destructive">
      <CircleAlertIcon />
      <AlertDescription>{errorMessage(error)}</AlertDescription>
    </Alert>
  );
}
