# Overnight report 2: steps 1–7 (2026-12-15/16)

**Status.** All seven steps are done. Nothing is pushed, in none of the three repositories.

**What you have now.** Web and admin run on the real API with Keycloak sign-in, and one command,
`make up` in `kubesec-deploy`, starts the whole product.

**What to do first.**

1. Run the stack with a Docker server once; only Podman was available here (section 2).
2. Push, then watch the first CI run with the new disk step (section 4, item 2).
3. Answer the questions in section 6. The refund and live-lesson questions block the next work.

## 1. Steps

| Step | Status | Result | Commits |
|---|---|---|---|
| 1. CI disk headroom | done, not seen in CI | `.github/actions/free-runner-disk` runs before every workspace build; the three Disk steps are kept | `e5670b7` |
| 2. A (D-22) | done | Reported labs and quizzes are stored with `verified: false` and have no effect. The server grades quizzes. An administrator can confirm one lesson, with a reason and an audit row | `e921553` |
| 3. B (D-44) | done | Every admin change and its audit row are one transaction. Tests break the connection and kill the process between the two: both exist or neither | `af8cf9f` |
| 4. C, admin endpoints | done; refund in sandbox only | Users, courses, exams, articles, payment detail and refund, CSV export. `/admin/labs` stays 501 | `86a8f09` `8342689` `b83b24a` `d5d5916` `e1baafa` `f8d8a67` |
| 5. Frontend | done | Both apps use the API on every screen that has one. Sample data is left only where no API exists (section 5) | frontend `940d0da` `9458394` `dd76388` `268fd9d` `a8a46ff` |
| 6. One compose | done; Docker server not tested | New repository `kubesec-deploy` | deploy `588ee1c` `9a7dc5d`, backend `4786ce0` |
| 7. Live lessons, foundation | done | `provider` per lesson (`youtube`, `bbb`), the `LiveProvider` trait with a fake, routes for teachers and administrators | `563aa18`, frontend `be2b77a` |

Fixes on the way: `631d902` (a test that started too early), `851f272`, `d340d09`, `b5e23a1` and
`3bf2e0b` (mistakes and gaps in the OpenAPI document that the frontend work showed).

## 2. How to run the stack

```sh
cd ~/code/Kubesec/kubesec-deploy
make up                              # or: make up COMPOSE="podman compose"
```

| Address | Login |
|---|---|
| <http://kubesec.localhost:8000> | `learner@kubesec.example` |
| <http://admin.kubesec.localhost:8000> | `admin@kubesec.example` |
| <http://mail.kubesec.localhost:8000> | none; every e-mail of the stack |

The password is `dev-Passw0rd-1` (`KUBESEC_DEV_PASSWORD` in `.env`, which `make up` creates). The first
build needs about 10 GB of disk. `make down` keeps the data, `make reset` deletes it. The README has the
rest.

**Tested from empty volumes:** `make up` with every image built, 28 minutes; again with nothing changed,
25 seconds; `make down` and `make reset`; each with Docker Compose or `podman compose` against Podman.
In Chromium and Firefox: sign in as learner, enrol, complete the video lesson, see 10 points, sign out,
sign in as administrator, open the admin screens. Also registration with the confirmation mail, the quiz,
a confirmed lab, and the certificate PDF. The exact list is in `kubesec-deploy/docs/verification.md`.

**Not tested:** a Docker server, and BuildKit builds of the images. This sandbox has only Podman. It also
needed one extra setting for healthchecks (`oom_score_adj`), which your machine should not need.

## 3. Checks

| Repository | Result |
|---|---|
| kubesec-backend | **250 tests pass**, 0 fail, 6 ignored; fmt, clippy, boundaries, deny and audit are clean |
| kubesec-frontend, unit | **109 tests pass**, 1 skipped; format, lint and typecheck are clean |
| kubesec-frontend, browser | **158 tests pass**: flows in both apps, and accessibility and overflow on every route at 1440 and 390 px. Run on `a8a46ff`; the only later commit adds generated API types |

The 6 ignored backend tests: two need a running Keycloak (I ran both against the local one; they pass), three fail
on purpose until a payment provider's documents are checked, one is a documentation example.

## 4. Not verified

1. **Docker** for `kubesec-deploy`, see section 2.
2. **CI.** None of these commits has run there. The `df` numbers from your last message did not arrive
   (it contained `<paste>`), so I do not know how much the new step frees.
3. **Refunds.** I found no verifiable merchant refund API for Payme or Click. `RefundGateway` therefore
   has only a sandbox implementation, and a real payment is refunded in the provider's cabinet.
4. **YouTube and BigBlueButton.** I did not read their documentation tonight. The `LiveProvider` trait is
   my idea of what both need; check it against their APIs before building on it.
5. **The design.** The v2.3 package is not on this machine, so the visual comparison was not repeated.
   These screens are not in the design, and I built them from its parts: checkout result, payment
   history, public certificate check, quiz lesson, exam start, and in admin sign-in, new user, user
   detail, new course, lesson editors, new exam, payment detail and exports.
6. **Texts.** The new Uzbek texts need a reader.
7. **From the first report, unchanged:** Click's documents and payment-page address, the open Payme
   points, a real SMTP relay, the production S3 store.

**Choices of mine that are easy to change:** 10 quiz attempts an hour; invitation link 3 days, password
link 1 hour; reading time at 200 words a minute; exports visible only to the administrator who asked, for
24 hours; every signed-in user may join a live lesson.

**Worth knowing:**

- Points and certificates that learners got from self-reported labs and quizzes before step 2 stay.
- "New user" in admin takes over an existing Keycloak account that has no profile yet.
- The role `content-editor` can be given, but the API grants it nothing so far.
- Lesson videos cannot be uploaded: there is no media module, so the player shows no video.
- Rootless Podman hides the browser's address, so session lists show the proxy's.

## 5. Sample data left in the frontend

Only with `NEXT_PUBLIC_USE_MOCKS=true`. The stack sets it to `true`; with `false` these screens say that
they are not available.

| App | Where | Waits for |
|---|---|---|
| web | Lab terminal with restart and stop; exam terminal | Lab orchestrator |
| web | `/play`, `/play/servers` | Lab orchestrator |
| web | CTF: active competition, flag and competition counters | CTF API |
| web | AI assistant card on the dashboard | AI assistant |
| web | `/verify` (code screen) | Your decision, question 7 |
| web | Contact form on `/about` | Contact API |
| admin | `/labs`, and the lab pools on the overview | `GET /admin/labs` |

**Not built at all:** `/classes` and `/live` in web, `/live` in admin (the menu links lead to a not-found
page), and the lists under two CTF tabs.

**Left out because the API has nothing for it:** promo code, card payment, deleting an account, course
ratings, views of articles, growth percentages and the report download on the overview. Two endpoints
have no screen yet: revoking a certificate, and hiding a comment or thread.

## 6. Open questions

1. **Refunds:** do you have refund documentation from Payme or Click? Without it, refunds stay in the
   provider's cabinet.
2. **Live lessons, who may join:** every signed-in user (now), only paying ones, or only a class?
3. **Live lessons, when to create the session:** now at the start. If a YouTube link must be shared days
   before, it has to be created when the lesson is planned.
4. **Live lessons, YouTube:** how does the teacher broadcast? Stream keys need encrypted storage (the spec
   names Vault), which does not exist yet.
5. **Prices** and the yearly discount (Q15); the seed has placeholders.
6. **Course price:** the design has a price per course, the spec has plans. The editor sets the plan. Is
   that right?
7. **`/verify`:** Keycloak confirms by link, not by code. Can the code screen go?
8. **Staff roles:** what may `content-editor`, `lab-operator` and `support` do?
9. **Admin two-factor sign-in, GitHub and Telegram sign-in:** still not set up in the realm (first report,
   section 4).

Every decision with its reason and how to reverse it: [decisions.md](decisions.md), D-47 to D-58, and
"The real API" in the frontend's `docs/decisions.md`.
