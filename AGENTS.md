# Working on bd-desktop

Read HANDOFF.md and docs/architecture.md; check branch/status. Keep catalog parsing and launcher state pure, and actual process effects tied to explicit user actions. No system settings, autostart or login-session installation during development. Use synthetic data and private headless tests; do not interact with the user's current desktop. Keep modules narrow. Run ./scripts/check; use Agent and Requested-by trailers and publish only when authorized.
