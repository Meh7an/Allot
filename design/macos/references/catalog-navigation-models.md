<!-- Copied verbatim by export_modules.py from design-wizard/references/catalog-navigation-models.md. Modules: nav.sidebar-content. Do not edit the module text; record changes in design/_archive/decision-log.yaml. -->

<!-- module: nav.sidebar-content -->
### Sidebar + content (`nav.sidebar-content`)
**Pick when:** SaaS, admin, tools, and any product with six or more destinations or a deep hierarchy on tablet and desktop. **Avoid when:** phone-only products or marketing pages.
**Axis:** deep, persistent; all primary destinations always visible, collapsible to a rail.
**Values:**

| Item | Value | Ev |
|---|---|---|
| Sidebar width | 240-280px | C |
| Collapsed rail | 56-72px (Material rail is 80dp; expanded rail 220-360dp) | C |
| Content max width | 1200-1440 | C |
| List-detail | List pane 320-400px; detail fluid; M3 supporting pane 360dp | C |
| Material panes | 1 pane compact and medium; 2 at expanded and large; consider 3 at extra-large; 24dp spacer | P |
| Apple (iOS 26) | Sidebars inset and built with Liquid Glass, content flows behind them; `NavigationSplitView` handles 2/3-column layouts | P |
| Windows | NavigationView-style pane on the left; Mica on window and title bar; Acrylic only on flyouts and menus | P |
| macOS | Sidebar + toolbar | P |

**Rules:**
- Use for ≥6 destinations or deep IA; hierarchical content adds breadcrumbs (iOS uses push). [C]
- Collapse to a rail instead of hiding; keep icon plus label tooltip in the rail. [K]
- Mobile fallback: bar at compact, rail at medium, sidebar at expanded and up. [C]
- Settings with 6 or more sections use a left nav; 5 or fewer use tabs. [C]
- Sidebar items need `aria-current` on the active page and a skip link to main content. [K]
- Every view needs a deep-linkable URL on web. [C]
**Preview:** a desktop frame with sidebar expanded, the same frame collapsed to a rail, and a tablet frame with the sidebar as an overlay.
**Pairs with:** `platform.responsive-web`, `platform.desktop-pro`, `flow.dashboard-first`, `flow.canvas-inspector`, `disclosure.balanced` **Clashes with:** `nav.single-page`, `platform.native-mobile` on phones
**Evidence:** [C] dimension defaults; [P] Material 3, Apple, Windows guidance
<!-- /module -->
