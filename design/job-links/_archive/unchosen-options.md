# Unchosen options, job card links (2026-12-23)

Each option has a board on the canvas (sources in `design/job-links/screens/`).

| Step | Option | What it was | Why not |
|---|---|---|---|
| 1 Hover | A Link | Hand cursor, underline on hover, muted while pressed | Web-like; no panel underlines text elsewhere; busy on monospace |
| 1 Hover | C Glyph | Open-window glyph after the command, folder glyph before the project, tint on hover | Two icons on every card; takes about 17 px from the shortened command |
| 2 Focus | A Ring | Platform focus ring only | Breeze's ring is 2.6:1 on white by itself |
| 2 Focus | C Accent underline | 2 px accent bar under the text | Fails 3:1 with Breeze blue; no panel draws focus that way |
| 3 Not working | B Plain, with a reason | Tooltip adds "Finished, so there is no app to show" or "This path is too long to open" | More to read and translate |
| 3 Not working | C Looks live, fails on click | Same look as a link; the click shows the failure note | Every click on a finished job fails |
| 4 Tooltips | B Action only | Tooltip shows only the action | The full command and path would no longer show anywhere |
| 4 Tooltips | C Unchanged | Today's tooltip | The action shows only in the menu |
| 5 Menu | A Two actions | Show the app, open the folder | No way forward when a link cannot act |
| 5 Menu | C Every card action | B plus Kill… with its confirm | Kill in a menu needs its own confirm on each panel |
| 6 Keyboard | B One stop per card | Tab to the card, arrows inside, Enter shows the app | A new pattern on four panels |
| 6 Keyboard | C Menu only | No new Tab stops; the menu key on Kill opens the menu | Keyboard users reach the actions only through a menu |
| 7 Failure | B System notification | "Couldn't show <App>" desktop notification | Noisy for a small miss |
| 7 Failure | C Bubble at the command | Tooltip-like bubble for 4 s | Covers the card below |
| 8 After click | B Close after every click | Always closes | The failure note is never seen |
| 8 After click | C Always stay open | Stays until you click away | Sits over the app just brought forward |
