# Video providers: facts from the official documentation

What the YouTube and BigBlueButton adapters (`crates/live/src/providers/`) rely on, with the page
each fact comes from. Read in December 2026. "Not documented" means the page says nothing about
it; the adapter then takes the safe option named next to it.

## YouTube Live Streaming API (YouTube Data API v3)

Base `https://youtube.googleapis.com/youtube/v3`. The method pages name the selector `part[]` and
describe it as a comma-separated list (`part=id,snippet,status`).

| Call | Request | Quota | Page |
| --- | --- | --- | --- |
| `liveBroadcasts.insert` | `POST /liveBroadcasts?part=…`; required `snippet.title`, `snippet.scheduledStartTime`, `status.privacyStatus` | 1 | [insert](https://developers.google.com/youtube/v3/live/docs/liveBroadcasts/insert) |
| `liveBroadcasts.update` | `PUT /liveBroadcasts?part=…`; body has `id`; part `snippet` requires `snippet.scheduledStartTime`; part `contentDetails` requires `monitorStream.enableMonitorStream` (the adapter sends `false`, on insert and on update) | 1 | [update](https://developers.google.com/youtube/v3/live/docs/liveBroadcasts/update) |
| `videos.list` | `GET /videos?id=…&part=id,status` | 1 | [videos.list](https://developers.google.com/youtube/v3/docs/videos/list) |
| `videos.update` | `PUT /videos?part=id,status`; a field of the part that is left out is cleared or reset (`status.embeddable` and `status.publicStatsViewable` to `false`) | 50 | [videos.update](https://developers.google.com/youtube/v3/docs/videos/update) |
| `liveBroadcasts.bind` | `POST /liveBroadcasts/bind?id=&streamId=&part=`; empty body; one stream per broadcast | 1 | [bind](https://developers.google.com/youtube/v3/live/docs/liveBroadcasts/bind) |
| `liveBroadcasts.transition` | `POST /liveBroadcasts/transition?id=&broadcastStatus=testing\|live\|complete&part=`; empty body; the bound stream must be `active` before `testing` or `live` | 1 | [transition](https://developers.google.com/youtube/v3/live/docs/liveBroadcasts/transition) |
| `liveBroadcasts.list` | `GET /liveBroadcasts?id=…&part=…` (exactly one of `id`, `mine`, `broadcastStatus`) | 1 | [list](https://developers.google.com/youtube/v3/live/docs/liveBroadcasts/list) |
| `liveBroadcasts.delete` | `DELETE /liveBroadcasts?id=`; 204, empty body | 1 | [delete](https://developers.google.com/youtube/v3/live/docs/liveBroadcasts/delete) |
| `liveStreams.insert` | `POST /liveStreams?part=…`; required `snippet.title`, `cdn.frameRate`, `cdn.ingestionType`, `cdn.resolution` | 1 | [insert](https://developers.google.com/youtube/v3/live/docs/liveStreams/insert) |
| `liveStreams.list` | `GET /liveStreams?id=…&part=…`; non-reusable streams are found only by `id` | 1 | [list](https://developers.google.com/youtube/v3/live/docs/liveStreams/list) |
| `liveStreams.delete` | `DELETE /liveStreams?id=`; not while bound to an active, pre-live or persistent broadcast | 1 | [delete](https://developers.google.com/youtube/v3/live/docs/liveStreams/delete) |
| `channels.list` | `GET /channels?part=snippet&mine=true` (OAuth required for `mine`) | 1 | [channels.list](https://developers.google.com/youtube/v3/docs/channels/list) |

- Quota: 10,000 units a day per Cloud project by default, reset at midnight Pacific Time; every
  call above except `videos.update` (50) costs 1, invalid requests too ([quota](https://developers.google.com/youtube/v3/determine_quota_cost)).
  One lesson costs about 15 units (insert, read back, stream insert, bind, list, stream list,
  transition ×2, status polls; after the lesson read, update, read back), and 1 more each time the
  stream key or the video's privacy is asked for; joining costs nothing (the embed address is built
  locally).
- Scope: every call above accepts `https://www.googleapis.com/auth/youtube` (method pages,
  "Authorization scopes"). The adapter asks only for this one.
- Broadcast resource ([liveBroadcasts](https://developers.google.com/youtube/v3/live/docs/liveBroadcasts)):
  - The broadcast id is also the id of its video ([life of a broadcast](https://developers.google.com/youtube/v3/live/life-of-a-broadcast), step 1.1).
  - `status.lifeCycleStatus`: `created`, `ready`, `testing`, `live`, `complete`, `revoked`,
    `testStarting`, `liveStarting`. `status.recordingStatus`: `notRecording`, `recording`, `recorded`.
  - `status.privacyStatus`: `public`, `unlisted`, `private`. "A private broadcast is only visible
    to users who have been explicitly invited to watch it, while an unlisted broadcast is visible
    to anyone with a link" ([getting started](https://developers.google.com/youtube/v3/live/getting-started)).
  - Changing the privacy later: "by modifying the broadcast resource or by setting the
    `privacyStatus` field of the corresponding video resource". `liveBroadcasts.update` takes the
    part `status` alone, and "Properties omitted from a specified writable part generally keep their
    existing values" (update page, read 2026-12-27). No page says whether a `complete` broadcast can
    still be updated; the errors page has 400 `MODIFICATION_NOT_ALLOWED` for a status that does not
    allow the change. So the adapter tries `liveBroadcasts.update` first and, when it is refused,
    `videos.update` with the video's other `status` fields sent back (D-272).
  - `snippet.isDefaultBroadcast` belongs to the deprecated "Stream now" workflow; it cannot be set.
    `liveStreams`' `snippet.isDefaultStream` is deprecated too: YouTube has made no default streams
    since October 2020. The adapter refuses both (D-271).
  - `contentDetails.monitorStream.enableMonitorStream` (default true): when true the broadcast must
    go through `testing` before `live`; "When false, you can move directly to live".
  - `contentDetails.enableEmbed` (default true): "Enabling embedding requires live embedding
    eligibility for the video" (otherwise `invalidEmbedSetting`, 400).
  - `contentDetails.recordFromStart` (default true): setting it to false needs a permission
    (`disableRecordingNotAllowed`, 403, on the [errors page](https://developers.google.com/youtube/v3/live/docs/errors));
    can't change once live. With `enableDvr` true too the recording plays right after the end;
    with `enableDvr` false it can take up to a day.
  - `enableAutoStart` / `enableAutoStop` default false.
  - `snippet.title` up to 100 characters, `snippet.description` up to 5000;
    `scheduledStartTime` at most 3 years ahead and must be in the future.
  - `status.selfDeclaredMadeForKids` can be set only on insert.
- Stream resource ([liveStreams](https://developers.google.com/youtube/v3/live/docs/liveStreams)):
  `cdn.ingestionInfo.streamName` is the stream key; `ingestionAddress`, `backupIngestionAddress`,
  `rtmpsIngestionAddress`, `rtmpsBackupIngestionAddress`; `cdn.ingestionType` `rtmp` (includes
  RTMPS); `cdn.resolution` and `cdn.frameRate` `variable` (both together); `status.streamStatus`
  `ready` / `active` / `inactive`; `contentDetails.isReusable` false = one broadcast only, "might be
  deleted by an automated process after the broadcast ends". Title 1–128 characters, no `<` `>`.
- Life of a broadcast: insert broadcast → insert stream → bind → (stream `active`) → transition
  `live` (5–10 s, up to a minute in `liveStarting`) → transition `complete`. To replace a stream:
  bind without `streamId` (or to a new stream), delete the old one ([life of a broadcast](https://developers.google.com/youtube/v3/live/life-of-a-broadcast), 3.5).
- Errors used ([errors](https://developers.google.com/youtube/v3/live/docs/errors)): 401
  `authTokenExpired` / `invalidCredentials`; 403 `errorStreamInactive`, `invalidTransition`,
  `redundantTransition`, `insufficientLivePermissions`, `liveStreamingNotEnabled`, `quotaExceeded`;
  404 `liveBroadcastNotFound`, `liveStreamNotFound`; 503 `errorExecutingTransition`. The JSON shape
  of an error body is not documented on these pages: the adapter decides by HTTP status alone
  (404 → not found, 401 → renew the token once, 429 and 5xx → unavailable, other 4xx → refused)
  and adds `error.errors[0].reason` to the message only when the body happens to have it.
- Embedded player: `https://www.youtube.com/embed/VIDEO_ID`
  ([player parameters](https://developers.google.com/youtube/player_parameters)).

## Google OAuth 2.0 for web server applications

[Page](https://developers.google.com/identity/protocols/oauth2/web-server).

- Authorization: `https://accounts.google.com/o/oauth2/v2/auth` with `client_id`, `redirect_uri`
  (must match a registered URI exactly: scheme, case, trailing slash), `response_type=code`,
  `scope` (space-delimited), `access_type=offline` (refresh token), `state` (CSRF; returned
  unchanged), `prompt=consent` (ask again; also the documented way to get a new refresh token
  when one exists), `include_granted_scopes`, `login_hint`. Errors come back as `?error=…`
  (`access_denied`).
- Code exchange: `POST https://oauth2.googleapis.com/token`, form body `code`, `client_id`,
  `client_secret`, `redirect_uri`, `grant_type=authorization_code`. Response `access_token`,
  `expires_in` (s), `refresh_token` (only with `access_type=offline`), `scope`, `token_type`
  (`Bearer`), `refresh_token_expires_in` (time-based access only). Bad code: `invalid_grant`.
- Refresh: same endpoint, `client_id`, `client_secret`, `grant_type=refresh_token`,
  `refresh_token`. `invalid_grant` = expired or revoked: connect again.
- Revoke: `POST https://oauth2.googleapis.com/revoke?token=…` with
  `Content-Type: application/x-www-form-urlencoded`; 200 = done, 400 = error. Revoking removes
  every scope granted to the project for that user, and "might take some time" to take effect.
- API calls carry `Authorization: Bearer <access token>`.
- DPoP is optional and the adapter does not use it. PKCE is not described on this page; the
  adapter sends an S256 challenge since D-219 (see the checklist below).
- Refresh tokens stop working when ([overview](https://developers.google.com/identity/protocols/oauth2#expiration)):
  the user revokes access; unused for six months; more than 100 refresh tokens per account per
  client (the oldest is dropped silently); **a project whose consent screen is "External" and
  "Testing" gets refresh tokens that expire after 7 days** — publish the consent screen (or use an
  "Internal" one) before production.

## BigBlueButton API

Current docs are version 4.0 ([API reference](https://docs.bigbluebutton.org/development/api/);
the site did not answer during this work, so its source in the official repository was read:
`bigbluebutton/bigbluebutton`, branch `v4.0.x-release`, `docs/docs/development/api.md` and
`docs/docs/data/*.tsx` for the parameter tables).

- Endpoint: `<server>/bigbluebutton/api/<call>?<query>&checksum=<hex>`; `bbb-conf --secret` prints
  the base URL (`…/bigbluebutton/`) and the shared secret. Responses are XML with `returncode`
  `SUCCESS` / `FAILED`, `messageKey`, `message`; every `FAILED` has a `messageKey` since 4.0.1
  (`notFound` for an unknown meeting on `getMeetingInfo`, `checksumError` for a bad checksum).
- Checksum ("API Security Model"): hex digest of `callName + queryString + sharedSecret`, where the
  query string is exactly the one sent, without `checksum`. SHA-1 in the example; sha256, sha384
  and sha512 are supported too, and a server may restrict them (`supportedChecksumAlgorithms`).
  Docs' test vector: call `create`, query `name=Test+Meeting&meetingID=abc123&attendeePW=111222&moderatorPW=333444`,
  secret `639259d4-9dd8-4b25-bf01-95f9567eaf4b` → SHA-1 `1fcbb0c4fc1f039f73aa6d697d2db9ba7f803f17`.
  For POST, the checksum covers the URL query only.
- `create`: idempotent; required `name` (2–64 characters since 2.6) and `meetingID` (letters,
  digits, `-`, `_`); `record` (default false; a playback is produced only if recording was started
  at least once), `autoStartRecording` (default false), `allowStartStopRecording` (default true),
  `logoutURL`, `meta_*` (e.g. `meta_bbb-recording-ready-url`), `meetingExpireIfNoUserJoinedInMinutes`
  (default 5: an empty meeting disappears), `meetingExpireWhenLastUserLeftInMinutes` (default 1).
  Response has `createTime`; a repeated call returns `SUCCESS` with `messageKey` `duplicateWarning`.
  `attendeePW` / `moderatorPW` are deprecated in favour of `role` on `join`.
- `join`: `fullName` (required, ≤255), `meetingID`, `role` `MODERATOR` | `VIEWER`, `userID`,
  `createTime` ("BigBlueButton will ensure it matches the 'createTime' for the session … This
  prevents a user from reusing their join URL for a subsequent session"), `redirect` (default:
  the browser is redirected into the client). **A join link has no documented expiry**; binding it
  to `createTime` is the only limit the API offers.
- `isMeetingRunning`: `meetingID` → `<running>true|false</running>`.
- `end`: `meetingID` → `SUCCESS` / `sentEndMeetingRequest`; ending takes a few seconds.
- `getRecordings`: `meetingID` (comma list), `recordID`, `state` (default published+unpublished),
  `meta_*`, `offset`, `limit` (1–100) → `recordings/recording` with `recordID`, `meetingID`,
  `published`, `state`, `playback/format` (`type` e.g. `presentation`, `podcast`; `url`).
- Recording ready callback ([API reference, "Recording ready callback URL"](https://docs.bigbluebutton.org/development/api/#recording-ready-callback-url);
  repository copy `docs/docs/development/api.md` on `v4.0.x-release`, re-read 2026-12-20): set
  `meta_bbb-recording-ready-url` on `create`. When processing finishes, BigBlueButton POSTs
  `application/x-www-form-urlencoded` with one parameter `signed_parameters`: "a JWT … encoded using
  the "HS256" method" whose payload has `meeting_id` ("as provided on the BigBlueButton create API
  call") and `record_id`; "The secret used to sign the JWT message will be the shared secret of the
  BigBlueButton API endpoint that was used to create the original meeting" (our `BBB_SECRET`). No
  `exp` or other claim is documented. Answers in the docs' table: 2xx = done; 3xx = error; 401 =
  "The shared secret does not match"; 410 = "a meeting/session/recording that has been deleted in
  the application"; "All other HTTP response codes will be treated as transient errors."
- The sender is `record-and-playback/core/scripts/post_publish/post_publish_recording_ready_callback.rb`
  (`v4.0.x-release`): `payload = { meeting_id: external_meeting_id, record_id: meeting_id }`,
  `JWT.encode(payload, secret)` with `secret = props[:securitySalt]` (ruby-jwt's default is HS256;
  its header has no `typ`). It sends **one** POST and does not retry: 410 and 404 are only logged,
  any other failure too. So the worker's recording poll (D-107) is what catches a notice we could
  not act on (503 while `getRecordings` does not list the recording yet).
- Callback destination policy (4.0, `record-and-playback/core/lib/recordandplayback/callback_destination.rb`):
  the callback is sent only over the protocols in bbb-web's `fetchUrlSupportedProtocols` (default
  `https`) and never to a host that resolves to a loopback, private, link-local or other
  non-public address unless `fetchUrlAllowedLocalHosts` lists it; a refused callback is only
  logged ("destination not allowed by the callback URL policy"). `KUBESEC_PUBLIC_API_URL` must
  therefore be a public `https` address, or the BigBlueButton server must allow ours.

## HashiCorp Vault Transit (production sealer, not built)

[Transit API](https://developer.hashicorp.com/vault/api-docs/secret/transit):
`POST /v1/<mount>/encrypt/<key>` with `plaintext` (base64) and `associated_data` (base64, for AEAD
key types) → `data.ciphertext` (`vault:v1:…`, names the key version); `POST /v1/<mount>/decrypt/<key>`
with `ciphertext` and the same `associated_data` → `data.plaintext` (base64). Token header
`X-Vault-Token`.

## Live calls to verify with real credentials

Everything above is tested only against fixtures. With a real channel and server, try these in
order and compare with "look for". Keep real ids, tokens and keys out of the repository.

### YouTube (a test channel first)

1. **Set-up.** Google Cloud project with the YouTube Data API v3 enabled; OAuth consent screen
   (in "Testing", add the test Google account as a test user: its refresh token then expires after
   7 days; publish before production); OAuth client "Web application" with the authorized
   redirect URI `KUBESEC_YOUTUBE_REDIRECT_URI` exactly (local stack:
   `http://localhost:8000/api/v1/youtube/oauth/callback`; core-api logs the value at start). The
   channel must be enabled for live streaming. Set `YOUTUBE_CLIENT_ID`, `YOUTUBE_CLIENT_SECRET`,
   `KUBESEC_SEALER_KEY`, `KUBESEC_LIVE_FAKE=false`. Look for: core-api logs "YouTube is enabled";
   `GET /api/v1/live/providers` lists youtube.
2. **Connect** (admin live page → connect → Google consent → core-api's callback → back on the
   admin live page). Look for: the consent page names the YouTube permission; the browser lands
   on `<KUBESEC_ADMIN_URL>/live?youtube=connected` with the channel shown;
   `live.provider_accounts.refresh_token_sealed` starts with `local:v1:`; audit
   `live.youtube_connect` `done`. `redirect_uri_mismatch` on Google's page means the registered
   address differs (scheme, host, port, path or a trailing slash). **PKCE (D-219):** Google's
   web-server page does not mention `code_challenge`; the installed-app page documents it on the
   same endpoints. If Google ignores it, connecting still works; if it refuses it, the token
   exchange fails with `youtube=refused&reason=code` and `invalid_grant` in core-api's log:
   then report it before removing PKCE. Declining on the consent page lands on
   `?youtube=denied`.
3. **Plan a lesson** (YouTube, access `class`, record on). Calls: token refresh,
   `liveBroadcasts.insert`, `liveStreams.insert`, `liveBroadcasts.bind`. Look for: YouTube Studio
   shows an upcoming **unlisted** broadcast with the title and time; no `invalidEmbedSetting`
   (embedding needs eligibility) or `invalidLatencyPreferenceOptions` (`low` latency).
   Plan one with access `public`: Studio shows it **unlisted** too (D-270).
4. **Plan with record off.** Look for: either accepted (`recordFromStart` false) or 409 with
   `disableRecordingNotAllowed` (the channel lacks the permission; D-101 keeps the refusal).
5. **Change** the planned lesson's title, time or access. Look for: Studio shows the change
   (`liveBroadcasts.update`).
6. **Stream key** in the studio page. Look for: an `rtmps://` server and a key; OBS connects with
   them. Rotate it before air: the new key works, the old one no longer does. Set the broadcast to
   public in YouTube Studio and ask for the key: 409 `video-not-unlisted`; save the lesson: the key
   is there again.
7. **Go on air before OBS streams.** Look for: 409 "start streaming from OBS". Then stream from
   OBS and go on air: `liveStreams.list` shows `active`, `transition` to `live`; the broadcast is
   `liveStarting`, then `live` within about a minute.
8. **Watch** as a class member on `/live/<id>`. Look for: the embedded player
   (`https://www.youtube.com/embed/<id>`) plays the live picture.
9. **End.** Look for: `transition` to `complete`; then `recordingStatus` `recorded` and the same
   embed address plays the recording (`GET /api/v1/live/<id>/recording`) of a lesson whose video
   stays unlisted. With the default setting YouTube Studio shows the video **private** within a
   minute. Note in core-api's or the worker's log and in Studio **which call did it**: does
   `liveBroadcasts.update` work on a `complete` broadcast, or was `videos.update` needed? After
   `videos.update` check that embedding is still allowed. Then choose "unlisted" in the studio: the
   recording plays on our page again.
10. **Cancel** another planned lesson. Look for: its broadcast and stream disappear from Studio.
    **Hide** a lesson on air: does the embedded player stop at once, or only on a reload?
11. **After an hour**, any call (e.g. status). Look for: a silent token refresh, no new consent.
12. **Quota.** Cloud console → APIs → YouTube Data API v3 → Quotas: about 15 units per lesson, 50 more when `videos.update` is needed.
13. **Errors.** On any refused call, note the JSON body: does it carry `error.errors[0].reason`?
14. **Disconnect.** Look for: `POST /revoke` 200; the Google account's "Third-party apps" no longer
    lists the app; the row in `live.provider_accounts` is gone; audit `live.youtube_disconnect`.

### BigBlueButton (version 4.0)

1. **Set-up.** On the server, `bbb-conf --secret` → `BBB_URL`, `BBB_SECRET`; check
   `supportedChecksumAlgorithms` in `/etc/bigbluebutton/bbb-web.properties` (set
   `BBB_CHECKSUM_ALGORITHM` if sha256 is not allowed). `KUBESEC_PUBLIC_API_URL` must be reachable
   from the BigBlueButton server. Look for: core-api logs "BigBlueButton is enabled".
2. **Plan** a lesson with record on. Look for: no call to BigBlueButton yet (row in
   `live.bbb_meetings`).
3. **Start** it. Look for: `create` answers `SUCCESS` (a `checksumError` means secret or
   algorithm); `getMeetings` on the server lists our lesson id as `meetingID`.
4. **Join as the teacher.** Look for: a redirect into the client as moderator; recording starts
   by itself (`autoStartRecording`) and can be paused.
5. **Join as a student.** Look for: viewer rights, our display name. Copy the join link, end and
   start the lesson again, open the old link: BigBlueButton refuses it (`createTime`).
6. **Status** while people are inside: `isMeetingRunning` `true`.
7. **End.** Look for: everybody leaves; the client's OK button leads to `<web>/live/<id>`.
8. **Recording.** After processing, BigBlueButton POSTs to `/api/v1/live/callbacks/bbb/recording-ready`.
   Look for: answer 204 in the server's recording logs (`Recording notifier successful`; "destination
   not allowed by the callback URL policy" means `fetchUrlSupportedProtocols` /
   `fetchUrlAllowedLocalHosts` refuse our address); our lesson becomes `recording_ready` with the
   `presentation` playback URL; the playback opens on our page. Check the JWT: header `HS256`,
   payload exactly `meeting_id` and `record_id`. Then post the same body with one character of the
   signature changed: 401, and nothing changes.
9. **Undocumented answers to note:** `getRecordings` for a meeting without recordings, and `end`
   for a meeting that is not running (which `messageKey`?).
