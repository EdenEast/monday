# CPU saturation during delegated verification

## Confirmed cause

The cancelled Opus V9 verification delegate launched a synthetic load experiment while debugging screenshot comparison nondeterminism. Its recorded command started 24 background workers using `timeout 200 node -e 'for(;;);'`, alongside two browser screenshot stress scripts. The stated purpose was to check the software-rendering comparison under load. This was unnecessary and outside ordinary UI verification.

The main thread observed Git for Windows timeout.exe processes carrying that exact command. Some observed timeout processes had other timeout processes as parents; the history does not establish why the wrappers multiplied. We did not reproduce the command because doing so would recreate the incident.

## Containment and prevention

The main thread cancelled the delegate. Subsequent process checks found zero timeout.exe processes, including the side-chat investigation. No synthetic load command was found in the V9 repository files by targeted text search. The load experiment lived in the delegate's ad hoc shell command, not the app.

Root AGENTS.md now prohibits unrequested synthetic stress tests, infinite load loops and process fan-out, and requires bounded sequential verification with explicit cleanup. This is a persistent agent instruction, not an operating-system execution block. No claim is made that it can prevent every future tool misuse.

The UI work remains paused. The side-chat investigation did not resume verification, alter mockups, or launch a replacement delegate. Main thread was idle when inspected.
