// The shared job-link cases (apps/gnome/tests/job-links-cases.mjs) on the widget's copy of the
// GNOME module, as QML loads it.

import { runJobLinkCases } from "../../gnome/tests/job-links-cases.mjs";
import * as links from "../tech.mehran.allot/contents/code/shared/job-links.mjs";

runJobLinkCases(links);
