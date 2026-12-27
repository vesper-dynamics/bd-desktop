# Desktop shell roadmap

1. Integrate the shell with the nested Baby Dragon compositor via layer-shell; verify panel geometry, input, popups and app launch inside an isolated session.
2. Add explicit task/workspace controls through a compositor-owned protocol. Support a proper launch service, localized names, icons and terminal launch.
3. Independent notification and status notifier services; separate system-service adapters for network, audio, power and settings.
4. Only after nested/physical testing, allow an explicitly installed desktop session. Keep existing Plasma intact.

- Feed authorized semantic application and focus observations into the existing collaboration engine. Supply relevant compact context views without duplicating history or requiring a model.
- Establish shared service state for cooperative functional peripheral views and an immersive mode that restores the same state.
