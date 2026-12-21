# Step 19 contract: three languages, phase 1

The brief is `~/code/Kubesec/STEP16.md` ("Three languages, phase 1"). PROGRESS.md records it as
step 19, because step 16 was the v2.4 design. Only the lead edits this file. Workers read it and
put questions in their final report.

## Languages

- `uz` is Uzbek in Latin script: the default, the fallback, and the source of meaning. `ru` is
  Russian and `en` is English. There is no Uzbek in Cyrillic.
- The switcher's names, in this order: "Oʻzbekcha", "Русский", "English".
- Intl tags: `uz-Latn-UZ`, `ru-RU`, `en-GB`. Time zone: `Asia/Tashkent`.
- Uzbek apostrophes: `ʻ` (U+02BB) in oʻ and gʻ, `ʼ` (U+02BC) for the tutuq belgisi. Never ' or `.
- The terms and their translations, the words that stay untranslated, and the style of each
  language are in `kubesec-frontend/docs/i18n-glossary.md`. Every worker that writes text
  follows it.
- The Russian and English you write are machine drafts. The review files
  (`docs/i18n-review-ru.md` and `docs/i18n-review-en.md`, one pair in each repository with
  texts) list every string for a human proofreader.
- No text a person sees says "Keycloak", in any language. Call it the sign-in page.

## Shared code (the lead's; ask in your report for changes)

| Where | What |
|---|---|
| frontend `packages/i18n` (`@kubesec/i18n`) | `locales`, `defaultLocale`, `LOCALE_COOKIE` (`NEXT_LOCALE`, 1 year), `TIME_ZONE`, `localeNames`, `intlLocales`, `isLocale`, `negotiateLocale(acceptLanguage)`; `formatDate`, `formatDayMonth`, `formatTime`, `formatDateTime`, `formatRelative`, `formatNumber`, `formatMoney`; `./check` (the catalogue check); `./leftovers` (`findUzbekLeftovers`, `collectPageText` for `page.evaluate`) |
| frontend `packages/api-client` | `createApiClient({ locale })` sends `Accept-Language: <locale>` |
| frontend `packages/auth` | `createApi({ getLocale })` passes the page's language to the client |
| frontend root | `pnpm i18n:check` (web and admin catalogues), `pnpm i18n:review` (writes the review files) |
| backend `platform::i18n` | `Locale` (default `Uz`; `accounts::domain::Locale` re-exports it), `Locale::negotiate`, `Locale::from_headers`, `Locale::from_tag`, the `RequestLocale` extractor (never rejects), and `plural_category(locale, count)`, which returns `One`, `Few`, `Many` or `Other` |

## Text rules (all repositories)

- Messages are ICU, with the same argument names and tags in all three languages. Plurals have
  `one`, `few`, `many` and `other` in Russian, `one` and `other` in English, and only `other` in
  Uzbek. Never join strings to make a sentence, and never use home-made placeholders such as
  `#[N]`.
- These stay untranslated in every language: `kubectl`, `Pod`, `NetworkPolicy`, `namespace`,
  YAML, commands, file paths, code, product names, and the glossary's other untranslated words.
- Numbers, dates and money go through the formatters, never through hand-written strings.
- User content is not translated in phase 1: course, lesson and lab texts, names, forum posts,
  certificate names. An element that shows content carries `lang` set to the content's language
  (WCAG 3.1.2). That is the API's `locale` when it sends one, otherwise `uz`. The leftover check
  skips elements whose `lang` differs from the page's.

## Web (worker W1)

- Routes live under `app/[locale]/…`. The routing is `defineRouting({ locales, defaultLocale: "uz",
  localePrefix: "always", localeCookie: { name: "NEXT_LOCALE", maxAge: 31536000 } })`. In
  `proxy.ts`, next-intl's `createMiddleware` runs together with the Auth.js session check, which
  stays as it is.
- `/` and paths without a prefix redirect to the signed-in user's profile language, else the
  cookie's, else `Accept-Language`'s, else `uz`.
- `<html lang={locale}>`. Titles and descriptions come from the catalogue.
  `alternates.languages` has `uz`, `ru`, `en` and `x-default` (→ `/uz/...`). The sitemap
  carries the alternates.
- The switcher sits next to the notifications. It keeps the page (`usePathname` +
  `router.replace(pathname, { locale })`). When the user is signed in, it sends `PATCH
  /api/v1/me/settings { "locale": … }`.
- Sign-in sends `signIn("keycloak", { redirectTo }, { ui_locales: locale })`.
- Problem texts: a lab code shows its catalogue text, as today. For any other problem, the page
  shows the `detail` (or `title`) the API sent in the request's language.

## Admin (worker W5)

- The language comes from the `NEXT_LOCALE` cookie; there is no prefix (frontend D-19.1). The
  order is the profile, then the cookie, then `Accept-Language`, then `uz`. The switcher is in
  the user menu, and it saves the choice to the profile.
- "Tarjimalar" (`/translations`) is read-only. For each UI catalogue (web, admin, sign-in pages,
  e-mails) and each language, it shows the keys that are there and the total. Below that come
  the content counters from the API (next section).

## API (workers W3a and W3b)

- **Problems**: `code` stays the same. `title`, `detail` and `errors[].message` come in the
  request's language (`Accept-Language`, else `uz`). Problem responses carry
  `Content-Language`.
- **Profile**: `locale` is set when the profile is inserted, from the first request's
  `Accept-Language` (no match means `uz`). `GET`/`PATCH /api/v1/me/settings` reads and changes
  it, as it does today. A change also sets the identity server's user attribute `locale`, so
  its e-mails (reset password and the others) come in that language. An invitation takes an
  optional `locale`; without one, it uses the request's language.
- **Written for a person, in that person's language**:
  - notifications in the recipient's current profile language;
  - e-mails the backend sends itself, in the recipient's language;
  - CSV export headers in the language of the admin who exports;
  - the certificate PDF in the learner's language at the time of issue, stored with the
    certificate;
  - the public verification response carries data, not sentences. The web page writes the
    sentences in the visitor's language.
- **Backend texts**: one mechanism for every module (W3a decides it and records why). A test
  fails on a missing key, an extra key, a different placeholder, or a missing plural form. A
  generator writes `kubesec-backend/docs/i18n-review-ru.md` and `-en.md` with the columns
  | Key | Uzbek | Russian (or English) | Where |.
- **Content for phase 2 (W3b)**:
  - Each course, module, lesson and lab template (and visual lesson, if the model exists) has
    per-language texts. The texts in today's tables are Uzbek; `uz` is required, `ru` and
    `en` are optional.
  - Each `ru` and `en` text has a status: `missing`, `draft` or `reviewed`. Learners get
    `reviewed` texts only.
  - Content responses (lists and details) add `locale`, the language of the text sent, and
    `localeFallback`, true when that differs from the request's.
  - Nothing is translated in this step.
- **Counters**: `GET /api/v1/admin/translations/summary` (the roles that may edit content) →
  `{ "items": [ { "kind": "course" | "module" | "lesson" | "labTemplate" | …, "total": n,
  "locales": { "ru": { "missing": n, "draft": n, "reviewed": n }, "en": { … } } } ] }`.

## Sign-in pages and identity e-mails (worker W4)

- Realm: `internationalizationEnabled: true`, `supportedLocales: ["uz", "ru", "en"]`,
  `defaultLocale: "uz"`. Realms that already exist need a runbook step (kcadm, with the
  docs cited).
- Theme: login messages in uz, ru and en (Keycloakify: `uz` as the extra language, its built-in
  `ru` and `en`, and our custom keys in all three). The switcher's labels match the site's.
  E-mail theme: `messages_{uz,ru,en}.properties` and `locales=uz,ru,en`, a subject per type and
  per language, and no "Keycloak". The test that checks the server's login keys runs once per
  language.
- Docs: in Keycloak's language order, the user's choice on the page comes first, then the
  profile, then the client's `ui_locales`, then the cookie, then `Accept-Language`, then the
  realm default ([user locale selection](https://www.keycloak.org/docs/latest/server_admin/index.html#_user_locale_selection)).
  A choice on the page "also updates" the user's locale.

## Owners (one branch and worktree each, under `~/code/Kubesec/.work/wt/19-<name>/<repo>`)

| Worker | Branch | Owns |
|---|---|---|
| W1 web routing | frontend `wip/19-web` | `apps/web/app/**`, `apps/web/proxy.ts`, `apps/web/i18n/**`, `apps/web/next.config.ts`, `apps/web/lib/routes.ts`, every `next/link` and `next/navigation` import in web and `packages/ui`; `e2e/**` except `e2e/api/admin.ts`, `e2e/api/labs-admin.ts`, the admin specs and the sign-in stack spec; the a11y and overflow specs for both apps |
| W6 web texts | frontend `wip/19-webtext` | `apps/web/components/**`, `apps/web/lib/**` (except `routes.ts`), `packages/ui/**` texts; hard-coded strings, formatters, problem texts and `lang` on content in web and `packages/ui` |
| W2-ru, W2-en | frontend `wip/19-ru`, `wip/19-en` | `apps/{web,admin}/messages/{ru,en}.json` only |
| W3a API | backend `wip/19-api` | `platform` (except `i18n.rs`, which is the lead's), `accounts`, `notifications`, `certificates`, `admin` exports, problem texts in every crate, the mailer; migrations in `accounts`, `notifications`, `certificates` and `admin` |
| W3b content | backend `wip/19-content` | the content model in `catalog` and `labs` (migrations, adapters, HTTP fields); the summary endpoint (a new file) |
| W4 theme | frontend and backend `wip/19-theme` | frontend `apps/auth-theme/**`, the theme entries in `packages/i18n/src/cli/review.ts` and a new stack spec for sign-in and e-mail languages; backend `infra/keycloak/**` and the realm section of `docs/runbook.md` |
| W5 admin | frontend `wip/19-admin` | `apps/admin/**` (except `messages/ru.json` and `messages/en.json`), `e2e/api/admin.ts`, `e2e/api/labs-admin.ts`, the admin specs |

- W1 and W5 add Uzbek keys only to `uz.json`. They rename or remove existing keys only when they
  must, and list those changes in the report. The lead has the new keys translated when merging.
- Backend workers touch the problem texts of the other worker's crates only through the shared
  mechanism. A conflict is the lead's to resolve.
- The OpenAPI schema and the frontend's generated client: the lead regenerates both when
  merging. Frontend workers code against the shapes above.

## Decision numbers

- Backend: lead D-198 to D-199, W3a D-200 to D-209, W3b D-210 to D-214, W4 D-215 to D-219.
- Frontend: lead D-19.1 to D-19.9, W1 D-19.10 to D-19.19, W5 D-19.20 to D-19.29, W4 D-19.30 to
  D-19.39, W6 D-19.40 to D-19.49.
- Use only what you need. The format is the existing one.

## How workers run things

- Frontend shell: `source /tmp/claude-1000/s/715265141547/scratchpad/fwtenv.sh`, then `cd` to the
  worktree. Install offline only (`pnpm install --offline --frozen-lockfile`). Add no new
  dependencies; if one is unavoidable, stop and report.
- Backend shell: `source /tmp/claude-1000/s/715265141547/scratchpad/w13env.sh`, then `cd` to the
  worktree. The shared test Postgres (127.0.0.1:44791) and Redis (127.0.0.1:45771) are
  running; leave them alone. `SQLX_OFFLINE=true`. After a `query!` change: make a fresh database
  on the shared Postgres (`createdb`-style SQL, a name of your own), run `~/.cargo/bin/sqlx migrate
  run` with `DATABASE_URL` set to it for **every** `crates/*/migrations` (the Makefile's `MODULES`
  leaves out `labs`), then `cargo sqlx prepare --workspace -- --all-targets --all-features`, and
  drop the database. `sqlx` is not on PATH.
- Browser tests against the fixture API (port 4010, web 3100, admin 3101) run one suite at a
  time across all workers: `flock ~/code/Kubesec/.work/locks/e2e.lock <command>`, at most 2
  Playwright workers. No container images, no real stack: the lead runs both at the end.
- Commits go through `/tmp/claude-1000/s/715265141547/scratchpad/commit.sh <absolute worktree>
  <message file>`. It sets the author "Axmedov Jaloliddin"; add no co-author or attribution
  lines. Never push. No secrets, no global installs. Nothing outside `~/code/Kubesec/` and the
  scratchpad.
- Read ranges, not whole large files. No full logs in reports. Stop everything you start.
- Final report, at most 300 words: what changed (commits), decisions, the checks you ran and
  their results, open questions, and what the lead must do when merging.
