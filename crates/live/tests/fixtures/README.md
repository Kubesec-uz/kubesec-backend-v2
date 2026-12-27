# Provider fixtures

Answers that `tests/providers.rs` serves from a local mock server (127.0.0.1, a free port) in the
place of Google and BigBlueButton. They are built from the providers' documentation, not recorded
from a real account; every id, token and key in them is fake. Sources: `docs/providers-notes.md`.

## `youtube/`

- `token-*.json`: the token endpoint's documented answer ("OAuth 2.0 for Web Server
  Applications", steps 5 and "Refresh an access token": `access_token`, `expires_in`, `scope`,
  `token_type`, `refresh_token`). `token-invalid-grant.json` carries the documented error code
  `invalid_grant` in the RFC 6749 `error` field. `token-exchange-no-scope.json` is a grant without
  the YouTube scope (granular consent).
- `broadcast*.json`, `stream*.json`, `channels*.json`: the documented resource representations
  (`liveBroadcast`, `liveStream`, `channel`, and the list responses with `items`) filled with fake
  values; one file per state the tests need (`lifeCycleStatus`, `recordingStatus`,
  `streamStatus`). `channels-none.json` is a list without `items`.
- `videos.json`, `video.json`: the documented `video` resource with its `status` part.
  `error-modification-not-allowed.json`: the Data API's documented error body with the reason that
  the Live Streaming API's error page lists for `liveBroadcasts.update`.

## `bbb/`

- `create.xml`, `isMeetingRunning-true.xml`, `end.xml`, `getRecordings.xml`, `join.xml`,
  `checksumError.xml`: the example answers of the BigBlueButton API reference, copied unchanged,
  except that `create.xml`'s `<voiceBridge>` lost the backticks around its tag name (a typo in
  the page that makes the XML invalid).
- Derived from them: `isMeetingRunning-false.xml` (`running` false, which the page names),
  `getRecordings-none.xml` (the example without its `<recording>` elements; the page shows no
  empty answer), `invalidMeetingIdentifier.xml` (the `messageKey` and message that the page's
  "Error handling" section gives as its example).
