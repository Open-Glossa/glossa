// Runs before everything else in the web build; the desktop and phone builds leave it out.

import { startWeb } from "./web";

if (import.meta.env.MODE === "web") startWeb();
