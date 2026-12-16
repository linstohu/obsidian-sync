import { z } from "zod";

// The CSP forbids eval; without this zod probes for it and the browser
// reports a violation. Imported first so it runs before any schema exists.
z.config({ jitless: true });
