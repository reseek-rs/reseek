/** Every route the demo answers, from each domain's fixtures */

import { activityRoutes } from "./activity.ts";
import { analysisRoutes } from "./analysis.ts";
import { applicationRoutes } from "./application.ts";
import { chatRoutes } from "./chat.ts";
import { fileRoutes } from "./files.ts";
import { jobRoutes } from "./jobs.ts";
import { liveRoutes } from "./live.ts";
import { logRoutes } from "./logs.ts";
import { profileRoutes } from "./profile.ts";
import type { Route } from "./router.ts";
import { searchRoutes } from "./searches.ts";
import { sessionRoutes } from "./session.ts";
import { telemetryRoutes } from "./telemetry.ts";
import { transferRoutes } from "./transfers.ts";
import { userRoutes } from "./users.ts";

export const routes: Route[] = [
  ...activityRoutes,
  ...analysisRoutes,
  ...applicationRoutes,
  ...chatRoutes,
  ...fileRoutes,
  ...jobRoutes,
  ...liveRoutes,
  ...logRoutes,
  ...profileRoutes,
  ...searchRoutes,
  ...sessionRoutes,
  ...telemetryRoutes,
  ...transferRoutes,
  ...userRoutes
];
