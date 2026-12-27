# Live lessons

Planned lessons with video from a provider, a chat and questions. The module is `crates/live`
(schema `live`). Routes are under `/api/v1/live`; administrators have the same under
`/api/v1/admin/live`. Provider API notes: [providers-notes.md](providers-notes.md).

## Providers

The live module plans and keeps state; a provider carries the video
(`crates/live/src/provider.rs`, `crates/live/src/providers/`).

| Provider | Settings | How it works |
|---|---|---|
| YouTube | `YOUTUBE_CLIENT_ID`, `YOUTUBE_CLIENT_SECRET`, `KUBESEC_SEALER_KEY`; `KUBESEC_YOUTUBE_REDIRECT_URI` | Broadcasts on one platform channel (YouTube Data API v3). An administrator connects the channel once in the admin app. The teacher streams with a stream key; viewers get an embedded player |
| BigBlueButton | `BBB_URL`, `BBB_SECRET`; `BBB_CHECKSUM_ALGORITHM` (default `sha256`); `KUBESEC_PUBLIC_API_URL` | One meeting per lesson. Each person joins through a link of ours that works once and for 60 seconds; the teacher joins as moderator, everyone else as viewer |
| Fake | `KUBESEC_LIVE_FAKE=true` | Replaces both and ignores their settings. No video, no network calls. For development |

- Only one of a pair of settings stops the server at start.
- With no provider, planning a lesson is refused (422 on `provider`) and the worker's recording
  poll does not run.
- A lesson's provider is chosen per lesson and is fixed once the provider has a session for it.

## Who plans and runs a lesson

- A user with the realm role `teacher` plans, changes, starts, ends and cancels **their own**
  lessons (`crates/live/src/adapters/http.rs`).
- An administrator does the same for any teacher's lesson through `/api/v1/admin/live`; those
  writes are audited (`live.create`, `live.update`, `live.start`, `live.end`, `live.cancel`).
- Both may choose what the lesson's YouTube video becomes after the lesson, and hide it (see
  "The YouTube video after the lesson"). These are audited whoever does them.
- A teacher may attach only a class they teach; an administrator any class.
- A lesson has a title, a start in the future, a length of 5 to 600 minutes and an optional
  description. It can be changed only while `scheduled`.

States (`crates/live/src/domain.rs`): `scheduled` → `live` → `ended` → `recording_ready`;
`cancelled` instead of going on air.

## Access levels

| `access` | Who may watch |
|---|---|
| `public` | Anyone, signed out too |
| `signed_in` (the default) | Any signed-in user |
| `class` | The lesson's teacher, administrators and the members of its class |

There is no access level by course: a lesson's `courseId` is a link and a filter, not a rule.

- A refused viewer gets 401 (`sign_in`) or 403 (`class_only`).
- Joining works only while the lesson is on air (409 otherwise). YouTube answers the embed
  address; BigBlueButton answers our single-use link, and access is checked again when it is
  opened.
- Attendance counts signed-in users who join while the lesson is on air, once each. The
  attendance route answers counts and a percentage, not names.
- The studio view is for the lesson's teacher and administrators. The stream key is given only
  to the assigned teacher, from 30 minutes before the start until the end, and is not part of
  the studio view. For YouTube the video's privacy is read again at each request: a key of a video
  that is not `unlisted` is refused (409 `video-not-unlisted`). Saving a planned lesson makes its
  video `unlisted` again.
- A viewer can ask for a reminder; when the lesson goes on air the event `live.reminder_due`
  becomes a notification.

## Recordings

- The platform stores only a URL (`recording_url`); the video stays at the provider. A lesson
  with a stored URL is `recording_ready`.
- YouTube: the worker's job `live-recording-poll` asks every 300 seconds about lessons that
  ended in the last 2 days and were set to record, unless their video is or becomes `private`.
- BigBlueButton: it calls `POST /api/v1/live/callbacks/bbb/recording-ready` with a token signed
  with `BBB_SECRET` (HS256); a bad signature is 401.
- `record: false` turns recording off at the provider when the lesson is created.
- `GET /live/{id}/recording` needs a signed-in user, for public lessons too, and the lesson's
  access rule. `recordingUrl` in a lesson's answer is null for a viewer the access rule refuses.
- No code deletes a recording, a chat message, a question or a lesson after a time. There is no
  retention rule.

## The YouTube video after the lesson

Until its lesson ends a broadcast is always `unlisted`, for `public` lessons too (D-270). Then the
video becomes `private` or stays `unlisted`:

| Video | On KubeSec | On YouTube |
|---|---|---|
| `private` (the default) | The recording cannot be watched: the lesson offers none (`recordingExpected: false`) and stays `ended` | Only the channel's owner and Google accounts the owner invites |
| `unlisted` | The recording can be watched under the lesson's access rule | Anyone who has the link |

- **The setting** `videoAfterLesson` (`live.settings`; admin app, Live page) counts for lessons
  that have no choice of their own. Changing it does not touch lessons that are over.
- **The lesson's own choice** wins (`videoAfterLesson` of a lesson: a value, or `null` for the
  setting). The lesson's teacher and administrators set it when they plan or change the lesson, and
  with `PUT …/live/{id}/video` at any time until it is cancelled. After the end the video is
  changed at once; a finished recording comes back when it is `unlisted` again (D-273).
- **"Hide on YouTube"** (`POST …/live/{id}/video/hide`) makes the video `private` now and writes
  `private` as the lesson's own choice, so nothing but a person's later choice undoes it (D-274).
  On air the first call is 409 `lesson-on-air`; `confirmLive: true` hides it, and viewers lose the
  picture.
- **How a change is made** (D-272). The wish is stored in `live.video_changes` in the transaction
  that ends or changes the lesson. A person's change is tried at once; the worker's job
  `live-video-privacy` (every 15 seconds) makes the rest. A change that fails is tried 10 times over
  about 34 hours, then it is `failed`. The admin app lists what does not work
  (`GET /admin/live/video-problems`) and can try again (`POST …/video/retry`).
- **Cancelled lessons.** A broadcast that was never on air is deleted (D-103). When YouTube does
  not answer, the worker does it later; what cannot be deleted is made `private`.
- **Audit** (`admin.audit_log`, target `live:<lesson>`): `live.video_after`, `live.video_hide`,
  `live.video_retry` by a person; `live.video_privacy` `done` or `failed` by the server (nil user
  id); `live.settings`.
- `GET …/live/{id}/video` reads the privacy from YouTube at each call and says when it could not
  (`privacy: null`, `problem`). With the fake provider it answers `simulated: true`.
- Administrators should not connect another YouTube channel while changes are waiting: the new
  channel cannot change the old one's videos, and they end as `failed` (`not_found`).

## Chat and questions

Tables: `live.chat_messages`, `live.questions`, `live.question_votes`, `live.mutes`,
`live.moderation_log` (migration `0003_chat.sql`).

- A chat message is 1 to 500 characters, a question 1 to 300.
- **Posting** (a message, a question, a vote) needs a signed-in user and a lesson on air. The
  access rule is checked again on each one; a viewer who lost access is disconnected.
- **Reading.** Signed-out viewers of a public lesson can read and cannot post. The history is
  readable during and after the lesson under the access rule.
- **Limits per user:** one message a second and 10 in 30 seconds; 3 questions a minute. At most
  5 sockets per user and lesson on one core-api instance.
- **Moderators** are the lesson's teacher and administrators. They delete and pin messages, mute
  a user for 1 to 1440 minutes or for the rest of the lesson, and approve, answer or hide
  questions. Every such action is written to `live.moderation_log`. The realm role `moderator`
  gives no rights here.
- **Moderated questions.** With `moderateQuestions` (the default) a viewer's question is pending
  until a moderator approves it. Pending and hidden questions are shown only to their author
  and the moderators.
- **Deleting** a message hides it from the history; the row keeps its text.
- **Transport.** `POST /live/{id}/chat/ticket` gives a ticket that works once and for 60
  seconds; the browser opens `GET /live/{id}/chat/ws` with it. The socket checks the `Origin`,
  takes frames up to 16 KiB and closes after 90 seconds without traffic. Redis carries chat
  events between core-api instances (`<prefix>:live:chat`) and the viewer counts.

## Privacy: what the code enforces

Each rule names where it is enforced. A rule that is not listed here is not in the code.

| Rule | Where |
|---|---|
| Every YouTube broadcast is `unlisted` until its lesson ends, whatever the access level: asked for on insert and update, read back before a stream key is stored, corrected before going on air (D-270) | `BROADCAST_PRIVACY`, `finish`, `start` in `crates/live/src/providers/youtube.rs` |
| The stream key is handed out only after YouTube says that the video is `unlisted` and not the channel's default broadcast (D-270, D-271) | `check_own` in `crates/live/src/providers/youtube.rs` |
| After the lesson the video becomes `private` unless the setting or the lesson says `unlisted` (D-272, D-273) | `crates/live/src/adapters/video.rs` |
| Only the lesson's teacher and administrators see the video's privacy, choose it or hide it | `crates/live/src/adapters/http.rs`, `crates/admin/src/adapters/live.rs` |
| Class lessons are left out of other people's lesson lists; a cancelled lesson shows only to its teacher | `crates/live/src/adapters/http.rs` |
| A refused viewer gets no join address and no recording URL | `check_watch`, `recording_url` in `crates/live/src/adapters/http.rs` |
| Viewers are a number. No route lists who is watching; attendance is counts | `crates/live/src/adapters/http.rs`, `adapters/hub.rs` |
| Lesson, join and chat answers have no e-mail field. A chat author is an id, a display name and a role | `crates/live/src/chat.rs` |
| A signed-out guest in a BigBlueButton room is named "Mehmon" with a random id | `crates/live/src/adapters/http.rs` |
| The room link answers with `no-store` and `no-referrer`, so the provider's join address is not cached or leaked by the referrer | same |
| The Google refresh token and the stream keys are stored sealed (AES-256-GCM, `KUBESEC_SEALER_KEY`), never in plain, and are hidden in debug output (D-100) | `crates/live/src/providers/youtube.rs`, `crates/platform/src/sealer.rs` |
| The YouTube connection uses a sealed OAuth state with a single-use nonce (10 minutes) and PKCE; the callback checks that the administrator is still active (D-219) | `crates/live/src/providers/youtube.rs`, `crates/admin/src/adapters/live_youtube.rs` |
| Disconnecting YouTube revokes the token at Google and deletes the stored account | `crates/live/src/providers/youtube.rs` |
| Provider HTTP clients follow no redirects | `crates/live/src/providers/mod.rs` |

What the code does **not** do, so that nobody assumes it:

- An `unlisted` broadcast can be watched on YouTube by anyone who has its address. The access
  rule guards who gets the address from us, not the video itself. Someone who saved the address
  can go on watching until the video is `private`.
- `GET /live/{id}` answers anyone who knows a lesson's id, signed out too, with its title, the
  teacher's name and the class's name. Only watching is guarded.
- The "private profile" setting is not applied to names in the live chat.
- A recording URL placed in a lesson text through a `video` block with `lectureId` is given to
  the readers of that text without a live access check (D-249).
- BigBlueButton's recording callback token needs no expiry (D-107).
- Nothing is deleted after a time (see Recordings).

## Not tested against the real services

The provider tests run against a mock with recorded fixtures (`crates/live/tests/fixtures/`).
The calls to check with real credentials are listed in [providers-notes.md](providers-notes.md).
