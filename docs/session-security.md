# Production session and keyring gate

The current bd-greeter is a synthetic protocol fixture: it cannot authenticate
a real account, collect a real password, connect to live greetd, open a PAM
session or launch a session. The bd-lock protocol probe is likewise not a
production screen lock. The nested desktop runs a deliberately isolated private
bus and does **not** bridge a user's existing Secret Service or keyring.
No session startup file, PAM configuration, greeter, keyring or password is
installed or edited by this development work.

A future production login may optionally use the distribution-supported PAM
integration of one chosen encrypted keyring/Secret Service provider. For example,
[GNOME Keyring's PAM documentation](https://wiki.gnome.org/Projects/GnomeKeyring/Pam)
describes cooperating with the authenticated PAM token and session lifecycle.
The [greetd IPC contract](https://man.archlinux.org/man/greetd-ipc.7) leaves
actual session start to greetd after successful authentication, explicit
StartSession and greeter exit. A frontend must not imitate that boundary.

Requirements before enabling even an experimental real auto-unlock:

- Establish a reviewed, trusted greeter-to-greetd connection and credential
  input boundary. Only the real authentication conversation may supply an
  authentication response; never retain, log, forward to another process,
  cache in configuration, store in a file or export it to the environment.
- Select a single distribution-supported keyring provider or leave keyrings
  locked. Have the authorized PAM authentication/session integration operate
  on its supported token; no separate password capture or replay by the shell,
  launcher or lock screen. No automatic unlock on passwordless, biometric,
  mismatched-password or autologin paths lacking an appropriate token. Do not
  weaken an encrypted keyring by setting an empty password.
- Provide explicit opt-in, secure service ownership and teardown. Establish
  the authenticated user's intended session bus and provider ownership;
  never bridge a nested development session to host secrets. Avoid unexpected
  shared services or repeated credential prompts.
- In a disposable VM only, verify successful/cancelled/rejected authentication,
  missing provider, mismatched token, passwordless login, keyring still locked
  when appropriate, logout/recovery and no visible credential in process
  arguments, environment, logs or persisted settings. Verify screen locking,
  trusted seat handoff and recovery independently.

The parent repository's `scripts/keyring-smoke` now verifies a real
GNOME Keyring daemon in a disposable user/mount/network/PID namespace
with the ordinary mapped UID, all capabilities dropped and no-new-privileges.
It uses a synthetic login token, checks encrypted backing bytes for the
absence of the fixture value, then restarts the daemon and verifies
unlock/retrieve/clear. This is provider-level evidence only.

No real PAM configuration is supplied here. No fixture response, screenshot,
presence of a Secret Service name or successful mock IPC exchange proves
real account authentication, PAM session integration or production auto-unlock. Keep the current host login manager and
existing encrypted keyrings untouched.
