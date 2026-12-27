# CTF

Capture-the-flag events: challenges, flags, events with a scoreboard. The module is
`crates/ctf` (schema `ctf`); its admin routes are in `crates/admin/src/adapters/ctf.rs`.
Decisions D-230 to D-237. Learners reach a challenge only through an event.

## Challenges

| Field | Values |
|---|---|
| `kind` | `static` (text and files) or `instance` (a lab environment per player) |
| `category` | `web`, `crypto`, `forensics`, `pwn`, `reverse`, `osint`, `k8s`, `linux`, `misc` |
| `difficulty` | `easy`, `medium`, `hard`, `insane` |
| `status` | `draft`, `published`, `archived` |
| `scoring` | `static` or `dynamic`, with `points`, `minPoints`, `decay` |

(`crates/ctf/src/domain.rs`.)

- Uzbek is the source; Russian and English are in `ctf.challenge_translations`. A missing
  translation falls back to Uzbek for the whole challenge, with `localeFallback`.
- The description is rich text (paragraphs and lists, safe links only), never HTML.
- A challenge has up to 10 hints, each with a cost and an optional delay.
- **Attachments.** At most 20 files per challenge, 20 MiB each, uploaded as the raw request body
  with `?name=`. They are stored under `ctf/<challenge>/<attachment>` in the bucket and served
  by core-api, always as a download (`application/octet-stream`, `nosniff`), to participants of
  a started event. Without storage the routes answer 503 `storage-off`. The server's 15-second
  request limit applies to the upload too (D-237).
- **Publishing** needs a flag (422 `ctf-flag-missing`), the flag key, and for an instance
  challenge a published lab template.
- No route deletes a challenge or an event.

## Flags

The keys come from the environment, none with a built-in default:

| Key | Used for |
|---|---|
| `KUBESEC_CTF_FLAG_KEY` (32 bytes, hex or base64) | The keyed hash (HMAC-SHA256) of static flags, submissions, dynamic flags and invite codes |
| `KUBESEC_CTF_FLAG_KEYS_OLD` (such keys, comma-separated) | Keys before it: what they made is still accepted, nothing new is made with them |
| `KUBESEC_SEALER_KEY` | Sealing regex flags (context `ctf-flag-regex:<challenge id>`) |

| Flag kind | What is stored | How a submission is checked |
|---|---|---|
| `static` | The keyed hash of the flag: `<key id>:<hash>`, both hex | The hash of what was typed equals the stored hash, compared in constant time |
| `dynamic` | Nothing in plain in the ctf schema. The flag is `KUBESEC{<32 hex>}`, computed from the key, the challenge and the user. Its hash is recorded in `ctf.dynamic_flags` before the instance starts | Computed again, under each configured key, and compared. In a team event a team mate's flag is also right |
| `regex` | The pattern, sealed. At most 500 characters, matched against the whole text | The pattern is opened and matched |

(`crates/ctf/src/flags.rs`, D-230, D-264.)

- The key id is 8 hex digits computed from the key. A hash from before the ids has none and is
  compared under every configured key.

- What is typed is trimmed by default and compared case-sensitively by default; a challenge can
  change both. A submission is 1 to 512 characters.
- A dynamic flag needs an `instance` challenge whose template declares the seed `flag` and uses
  `{flag}` in its setup.
- **Without `KUBESEC_CTF_FLAG_KEY`** these answer 503 `ctf-off`: submitting, joining an invite
  event, starting a dynamic instance, setting a static or dynamic flag, publishing a challenge
  or an event, issuing an invite code.
- **Without `KUBESEC_SEALER_KEY`** setting a regex flag is refused (422) and checking one
  answers 503 `ctf-off`.
- No JSON answer and no audit entry carries a flag, a hash or a pattern. The one exception is
  the YAML export, an administrator's route (below).
- The submission log (`ctf.submissions`) keeps who, which challenge, when, whether it was right,
  the keyed hash of what was typed and its length. Never the text. Administrators see the
  length only (D-236).
- The plain dynamic flag of a live instance is in `labs.session_seeds`, like every lab seed,
  while the session's row lives: the orchestrator needs it to place it (D-231).
- With `KUBESEC_ENV=production` core-api does not start without a random flag key (D-263).
- After a change of `KUBESEC_CTF_FLAG_KEY`, stored hashes, invite codes and the flags of running
  instances stay valid while the earlier key is in `KUBESEC_CTF_FLAG_KEYS_OLD`, and are useless
  without it ([runbook.md](runbook.md), section 6).

## Events

An event has a start, an end, an optional freeze time, an access kind and a mode. Its state is
derived from the clock and `published_at`, not stored (`crates/ctf/src/domain.rs`):

`draft` (not published) → `scheduled` (published, before the start) → `running` → `frozen`
(from `freezeAt` to the end) → `finished`.

| Setting | Values |
|---|---|
| `access` | `everyone` (any signed-in user with a confirmed e-mail), `class` (members of one class), `invite` (a code) |
| `mode` | `solo` or `teams` (`maxTeamSize` 2 to 20) |

- **Publishing** needs the flag key, at least one challenge, every challenge published, and an
  invite code for an invite event. Unpublishing works only before the start.
- **After the start** the start time, access, class, mode and team size are fixed (409
  `ctf-event-started`), and challenges cannot be removed, only hidden. The end can only move
  later.
- **Joining** is possible before the start and until the end. Before the start a learner sees no
  challenges. After the end submitting stops and the challenge texts stay readable to
  participants.
- **Invite codes** are 10 characters, shown once, stored only as a keyed hash.
- **Teams.** A participant creates a team (and becomes its captain) or joins one by its 8-character
  code. A team cannot take members after its first solve (`ctf-team-locked`) or beyond its size
  (`ctf-team-full`). In a team event submitting and taking hints need a team. There are no
  routes to leave, remove a member or rename.
- `writeupsOpen` is a switch learners see. The backend stores no write-ups.

## Submitting a flag

`POST /api/v1/ctf/events/{slug}/challenges/{id}/submit` with `{flag}`.

```mermaid
sequenceDiagram
    actor P as Participant
    participant A as core-api (ctf)
    participant R as Redis
    participant DB as PostgreSQL
    participant W as worker

    P->>A: POST .../submit {flag}
    A->>R: count this try (per user, per user and challenge)
    alt over a limit
        A-->>P: 429 with Retry-After (not evaluated, not logged)
    else within the limits
        A->>A: normalise, hash or match the flag
        alt wrong
            A->>DB: submission row (hash and length), maybe an incident
            A-->>P: 200 {correct: false}
        else right
            A->>DB: one transaction: submission, solve, points at solve, outbox ctf.solved
            A-->>R: publish a scoreboard nudge
            A-->>P: 200 {correct: true, pointsAwarded, firstBlood}
            W->>DB: relay ctf.solved to gamification (KUBE, first-flag)
        end
    end
```

- A wrong answer is always `{correct: false}`, with nothing else.
- Submitting is refused (409) before the start, after the end, for a hidden challenge, for a
  disqualified participant and for a challenge already solved.
- Submitting another participant's dynamic flag is answered like any wrong flag and recorded as
  a `shared_flag` incident naming both users. Issued dynamic flags are looked up per challenge,
  so the other user may be from another event that uses the same challenge.

## Scoring

(`crates/ctf/src/domain.rs`, `crates/ctf/src/adapters/board.rs`; D-233 to D-235.)

- **Static** challenge: `points`.
- **Dynamic** challenge: `value = max(minPoints, points − floor((points − minPoints) × n² / decay²))`,
  where `n` is the number of earlier solves in the event. With 500 points, a minimum of 100 and
  a decay of 10: 500 with no solve, 496 after one, 400 after five, 100 after ten.
- The scoreboard is computed on every read. Every solver of a dynamic challenge has the current
  value, so earlier scores fall as more solve it.
- **Hints** are taken explicitly, free ones too. The cost is charged once per scorer (the team
  in a team event) and subtracted from the event score. A delay counts from the event's start.
- **First blood** is the first solve of a challenge in the event. It is a counter on the board,
  not extra points.
- **Order**: points, then the earlier last solve.
- **Hidden** challenges give no points while hidden.
- **Disqualified** scorers are absent from the learners' board and from the solve counts;
  administrators see them unranked with the reason.
- **Freeze.** From `freezeAt`, and after the end until an administrator sets
  `scoreboardRevealed`, learners get the board as it was at the freeze. A challenge's value and
  solve count stay live.
- **Names.** A row's `name` is null for a private profile, except for oneself.
- **Who may read it.** The board and the stream of an `everyone` event are for any signed-in
  user; of a `class` or `invite` event for its participants.
- **KUBE.** A solve publishes the outbox event `ctf.solved` with the value at that moment. The
  gamification module credits it once to the user who typed the flag and awards `first-flag`.
  A later disqualification or a falling value takes nothing back: the ledger is not the
  scoreboard.

`GET /api/v1/ctf/events/{slug}/stream` is a server-sent event stream fed by the Redis channel
`<prefix>:ctf:event:<id>`. It carries only the nudges `scoreboard` and `event`; the client reads
the data again.

## Limits

(`crates/ctf/src/adapters/limits.rs`, D-236.)

| What | Limit | Effect |
|---|---|---|
| Submissions | 10 a minute per user; 5 a minute per user and challenge (sliding windows) | 429 with `Retry-After`; the try is not evaluated and not logged |
| Wrong invite codes and team codes | 10 in 10 minutes per user, counted together | 429 |
| Wrong flags | 15 in 5 minutes by one user in one event | One `wrong_burst` incident; nothing is blocked |

## Instances through labs

An `instance` challenge's environment is an ordinary lab session with the purpose `ctf`
(D-231). The ctf module asks for it through the port `labs::app::LabInstances` and never talks
to a driver.

- `POST …/challenges/{id}/instance` starts it and answers the session id. From there the
  learner uses the normal lab routes.
- Everything a learner's own lab start checks applies: confirmed e-mail, the template's plan,
  the kill switch, the queue, one live session per user, the daily minutes, the template's time
  limit.
- For a dynamic flag the ctf module passes one seed value, `flag`. A static challenge has no
  instance (422).
- `ctf.instances` records which session belongs to which event, challenge and user.

## Administrators

All under `/api/v1/admin/ctf`, for administrators only, each write audited in its transaction
(`ctf.challenge_create`, `ctf.event_publish`, `ctf.disqualify` and the rest; targets
`ctf-challenge:<id>` and `ctf-event:<id>`).

- **Challenges:** list, create, read, change; translations; hints; attachments; status; a
  preview of what a learner would get; YAML import, validate and export; the schema.
- **Events:** list, create, read, change; the ordered challenge list; publish and unpublish; a
  new invite code; the monitor (participants, instances started, solves and wrong tries per
  challenge, recent submissions, incidents); the full scoreboard, never frozen; the submission
  log.
- **During an event:** hide or show a challenge, add a hint, extend the end, disqualify a user
  or a team with a reason and reinstate them, open or close write-ups, reveal the final board.

## YAML

A challenge can be exported and imported as one YAML document, checked against
`api/ctf-challenge.schema.json` with the line and column of every error (D-232).

```yaml
slug: first-flag
kind: static
category: misc
difficulty: easy
title: "First flag"
scoring: static
points: 100
flag:
  kind: static
  value: "KUBESEC{example}"
```

- Required keys: `slug`, `kind`, `category`, `difficulty`, `title`, `scoring`, `points`. Unknown
  keys are refused.
- On import the flag is `{kind, value}` (hashed at once), or `{kind, hash}` for a static flag and
  `{kind, sealed}` for a regex one. The last two need the file's `id`, because hash and sealed
  text are bound to it, and work only on a server with the same keys.
- Export writes `hash` for a static flag, `sealed` for a pattern, nothing for a dynamic one, and
  always the `id`. It never writes the plain flag. It is the one answer that carries a keyed
  hash.
- Import replaces the challenge with the file's `id`. A file without an `id` replaces the
  challenge with its slug, else creates a draft. A file without a flag keeps the existing one.
- Attachments are listed in an export (name and SHA-256) and ignored on import.

## What needs the real cluster

The tests run on the fake lab driver and with an in-memory object store. Not shown by them
(D-231, D-237):

- the flag really inside the pod of an instance;
- that two players' instances cannot reach each other;
- the template's setup step on the real drivers;
- attachments against a real S3 server.
