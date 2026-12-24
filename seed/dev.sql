-- Development seed: neutral placeholder content only (spec §8.1). No real people, prices or
-- statistics. Safe to run repeatedly (fixed ids, ON CONFLICT (id) DO NOTHING).
-- Run after migrations: `make seed`.

BEGIN;

INSERT INTO catalog.courses
  (id, slug, code, title, level, tag, cover, blurb, summary, description, topics, outcomes, authors,
   status, price_plan, featured_rank, has_certificate, published_at)
VALUES
  ('01900000-0000-7000-8000-000000000001', 'namuna-kurs-1', 'NMN-101', '[KURS NOMI] 1', 1,
   'practical', 'navy', '[QISQA TAVSIF]', '[XULOSA]', '[KURS HAQIDA]', ARRAY['[MAVZU]', '[MAVZU]'],
   ARRAY['[NATIJA]', '[NATIJA]'], '[{"name": "[MUALLIF]", "role": "[LAVOZIM]"}]', 'published', 'free', 1,
   true, now()),
  ('01900000-0000-7000-8000-000000000002', 'namuna-kurs-2', 'NMN-201', '[KURS NOMI] 2', 2,
   'cert-prep', 'blue', '[QISQA TAVSIF]', '[XULOSA]', '[KURS HAQIDA]', ARRAY['[MAVZU]'],
   ARRAY['[NATIJA]'], '[{"name": "[MUALLIF]", "role": "[LAVOZIM]"}]', 'published', 'pro', 2, true, now()),
  ('01900000-0000-7000-8000-000000000003', 'namuna-kurs-3', 'NMN-301', '[KURS NOMI] 3', 3,
   'new', 'green', '[QISQA TAVSIF]', '[XULOSA]', '[KURS HAQIDA]', ARRAY['[MAVZU]'],
   ARRAY['[NATIJA]'], '[]', 'published', 'team', NULL, true, now()),
  ('01900000-0000-7000-8000-000000000004', 'namuna-qoralama', 'NMN-001', '[QORALAMA KURS]', 1,
   'practical', 'amber', '[QISQA TAVSIF]', '', '', '{}', '{}', '[]', 'draft', 'free', NULL, false, NULL)
ON CONFLICT (id) DO NOTHING;

INSERT INTO catalog.modules (id, course_id, position, title) VALUES
  ('01900000-0000-7000-8001-000000000011', '01900000-0000-7000-8000-000000000001', 0, '[MODUL] 1'),
  ('01900000-0000-7000-8001-000000000012', '01900000-0000-7000-8000-000000000001', 1, '[MODUL] 2'),
  ('01900000-0000-7000-8001-000000000021', '01900000-0000-7000-8000-000000000002', 0, '[MODUL] 1'),
  ('01900000-0000-7000-8001-000000000031', '01900000-0000-7000-8000-000000000003', 0, '[MODUL] 1')
ON CONFLICT (id) DO NOTHING;

INSERT INTO catalog.lessons
  (id, course_id, module_id, slug, kind, position, title, short_title, duration_seconds,
   question_count, lab_template, body)
VALUES
  ('01900000-0000-7000-8002-000000000111', '01900000-0000-7000-8000-000000000001',
   '01900000-0000-7000-8001-000000000011', 'kirish', 'video', 0, '[DARS] Kirish', NULL, 300, NULL, NULL, NULL),
  ('01900000-0000-7000-8002-000000000112', '01900000-0000-7000-8000-000000000001',
   '01900000-0000-7000-8001-000000000011', 'matn', 'text', 1, '[DARS] Matn', NULL, NULL, NULL, NULL,
   '{"blocks": [{"type": "h2", "id": "bolim", "text": "[SARLAVHA]"}, {"type": "p", "content": ["[MATN] ", {"code": "kubectl get pods"}]}]}'),
  ('01900000-0000-7000-8002-000000000121', '01900000-0000-7000-8000-000000000001',
   '01900000-0000-7000-8001-000000000012', 'lab-01', 'lab', 0, '[LAB VAZIFASI]', 'Lab 01', NULL, NULL,
   'logs-find-crash',
   '{"name": "Lab 01 · [NOMI]", "description": "[VAZIFA]", "steps": [{"text": "[QADAM]", "command": "kubectl get pods"}], "hint": "[MASLAHAT]", "files": [{"name": "pod.yaml", "content": "apiVersion: v1\nkind: Pod\n"}]}'),
  ('01900000-0000-7000-8002-000000000122', '01900000-0000-7000-8000-000000000001',
   '01900000-0000-7000-8001-000000000012', 'test-01', 'quiz', 1, '[TEST]', NULL, NULL, 3, NULL, NULL),
  ('01900000-0000-7000-8002-000000000211', '01900000-0000-7000-8000-000000000002',
   '01900000-0000-7000-8001-000000000021', 'kirish', 'video', 0, '[DARS] Kirish', NULL, 420, NULL, NULL, NULL),
  ('01900000-0000-7000-8002-000000000311', '01900000-0000-7000-8000-000000000003',
   '01900000-0000-7000-8001-000000000031', 'kirish', 'video', 0, '[DARS] Kirish', NULL, 360, NULL, NULL, NULL)
ON CONFLICT (id) DO NOTHING;

-- Lesson lab-01 runs the seed lab logs-find-crash (step 13, D-127); databases seeded before it
-- had a placeholder template. It is a catalogue draft (no lab VMs on this lab host), so the dev
-- stack does not publish it (D-188): an administrator publishes it in the admin app.
UPDATE catalog.lessons SET lab_template = 'logs-find-crash'
WHERE id = '01900000-0000-7000-8002-000000000121' AND lab_template = '[SHABLON]';

-- Lessons lab-02 and lab-03 run the two k8s seed labs, so that a learner can start every seed lab.
INSERT INTO catalog.lessons
  (id, course_id, module_id, slug, kind, position, title, short_title, duration_seconds,
   question_count, lab_template, body)
VALUES
  ('01900000-0000-7000-8002-000000000123', '01900000-0000-7000-8000-000000000001',
   '01900000-0000-7000-8001-000000000012', 'lab-02', 'lab', 2, '[LAB VAZIFASI] 2', 'Lab 02', NULL, NULL,
   'pss-fix-privileged',
   '{"name": "Lab 02 · [NOMI]", "description": "[VAZIFA]", "steps": [{"text": "[QADAM]", "command": "kubectl get pods -n team-a"}], "hint": "[MASLAHAT]", "files": []}'),
  ('01900000-0000-7000-8002-000000000124', '01900000-0000-7000-8000-000000000001',
   '01900000-0000-7000-8001-000000000012', 'lab-03', 'lab', 3, '[LAB VAZIFASI] 3', 'Lab 03', NULL, NULL,
   'netpol-default-deny',
   '{"name": "Lab 03 · [NOMI]", "description": "[VAZIFA]", "steps": [{"text": "[QADAM]", "command": "kubectl get networkpolicy -n team-a"}], "hint": "[MASLAHAT]", "files": []}')
ON CONFLICT (id) DO NOTHING;

-- The quiz of lesson test-01, graded by the server: three placeholder questions, the first option
-- of each is right.
INSERT INTO assessment.quizzes (id, lesson_id, pass_mark) VALUES
  ('01900000-0000-7000-8007-000000000001', '01900000-0000-7000-8002-000000000122', 60)
ON CONFLICT (id) DO NOTHING;

INSERT INTO assessment.questions (id, quiz_id, position, text, hint) VALUES
  ('01900000-0000-7000-8008-000000000001', '01900000-0000-7000-8007-000000000001', 0, '[SAVOL] 1', '[MASLAHAT]'),
  ('01900000-0000-7000-8008-000000000002', '01900000-0000-7000-8007-000000000001', 1, '[SAVOL] 2', NULL),
  ('01900000-0000-7000-8008-000000000003', '01900000-0000-7000-8007-000000000001', 2, '[SAVOL] 3', NULL)
ON CONFLICT (id) DO NOTHING;

INSERT INTO assessment.options (id, question_id, position, text, is_correct) VALUES
  ('01900000-0000-7000-8009-000000000011', '01900000-0000-7000-8008-000000000001', 0, '[JAVOB] A', true),
  ('01900000-0000-7000-8009-000000000012', '01900000-0000-7000-8008-000000000001', 1, '[JAVOB] B', false),
  ('01900000-0000-7000-8009-000000000013', '01900000-0000-7000-8008-000000000001', 2, '[JAVOB] C', false),
  ('01900000-0000-7000-8009-000000000021', '01900000-0000-7000-8008-000000000002', 0, '[JAVOB] A', true),
  ('01900000-0000-7000-8009-000000000022', '01900000-0000-7000-8008-000000000002', 1, '[JAVOB] B', false),
  ('01900000-0000-7000-8009-000000000023', '01900000-0000-7000-8008-000000000002', 2, '[JAVOB] C', false),
  ('01900000-0000-7000-8009-000000000031', '01900000-0000-7000-8008-000000000003', 0, '[JAVOB] A', true),
  ('01900000-0000-7000-8009-000000000032', '01900000-0000-7000-8008-000000000003', 1, '[JAVOB] B', false),
  ('01900000-0000-7000-8009-000000000033', '01900000-0000-7000-8008-000000000003', 2, '[JAVOB] C', false)
ON CONFLICT (id) DO NOTHING;

INSERT INTO catalog.paths (id, slug, kind, title, level, description, position, status) VALUES
  ('01900000-0000-7000-8003-000000000001', 'namuna-kasb-treki', 'career', '[KASB TREKI]', 2, '[TAVSIF]', 1, 'published'),
  ('01900000-0000-7000-8003-000000000002', 'namuna-oquv-yoli', 'path', '[OʻQUV YOʻLI]', 1, '[TAVSIF]', 2, 'published'),
  ('01900000-0000-7000-8003-000000000003', 'namuna-sertifikat', 'cert', '[SERTIFIKAT YOʻLI]', 3, '[TAVSIF]', 3, 'published')
ON CONFLICT (id) DO NOTHING;

INSERT INTO catalog.path_items (path_id, position, course_id) VALUES
  ('01900000-0000-7000-8003-000000000001', 1, '01900000-0000-7000-8000-000000000002'),
  ('01900000-0000-7000-8003-000000000002', 1, '01900000-0000-7000-8000-000000000001'),
  ('01900000-0000-7000-8003-000000000003', 1, '01900000-0000-7000-8000-000000000003')
ON CONFLICT (path_id, position) DO NOTHING;

INSERT INTO catalog.doc_groups (id, slug, title, position) VALUES
  ('01900000-0000-7000-8004-000000000001', 'asoslar', '[BOʻLIM]', 1)
ON CONFLICT (id) DO NOTHING;

INSERT INTO catalog.docs_pages (id, group_id, slug, label, title, lead, blocks, position, status) VALUES
  ('01900000-0000-7000-8005-000000000001', '01900000-0000-7000-8004-000000000001', 'sahifa-1',
   '[SAHIFA] 1', '[SARLAVHA]', '[LID]',
   '[{"type": "h2", "id": "a", "text": "[SARLAVHA]"}, {"type": "p", "content": ["[MATN]"]}, {"type": "callout", "content": ["[ESLATMA]"]}]',
   1, 'published'),
  ('01900000-0000-7000-8005-000000000002', '01900000-0000-7000-8004-000000000001', 'sahifa-2',
   '[SAHIFA] 2', '[SARLAVHA]', '[LID]', '[{"type": "code", "text": "kubectl get pods"}]', 2, 'published')
ON CONFLICT (id) DO NOTHING;

INSERT INTO catalog.articles
  (id, slug, tag, title, excerpt, author_name, read_minutes, blocks, status, published_at)
VALUES
  ('01900000-0000-7000-8006-000000000001', 'namuna-maqola-1', 'security', '[MAQOLA SARLAVHASI] 1',
   '[QISQA MAZMUN]', '[MUALLIF]', 5,
   '[{"type": "h2", "text": "[SARLAVHA]"}, {"type": "p", "text": "[MATN]"}, {"type": "code", "text": "kubectl get pods"}]',
   'published', now() - interval '2 days'),
  ('01900000-0000-7000-8006-000000000002', 'namuna-maqola-2', 'kubernetes', '[MAQOLA SARLAVHASI] 2',
   '[QISQA MAZMUN]', '[MUALLIF]', 3, '[{"type": "p", "text": "[MATN]"}]', 'published', now() - interval '1 day')
ON CONFLICT (id) DO NOTHING;

-- Billing: placeholder prices (Q15). 100 tiyin is deliberately not a real price; an admin sets
-- the real ones. The team plan has no price, so it is not on sale.
INSERT INTO billing.plan_prices (plan, period, amount_tiyin) VALUES
    ('pro', 'monthly', 100),
    ('pro', 'yearly', 100)
ON CONFLICT (plan, period) DO NOTHING;

-- Community events: placeholders, dated relative to the seeding time.
INSERT INTO community.events (id, kind, title, description, starts_at, place) VALUES
    ('01940000-0000-7000-8000-00000000e001', 'meetup',   '[TADBIR NOMI]', '[TAVSIF]', now() + interval '7 days',  '[SHAHAR] · [JOY]'),
    ('01940000-0000-7000-8000-00000000e002', 'ctf',      '[TADBIR NOMI]', '[TAVSIF]', now() + interval '14 days', '[JOY]'),
    ('01940000-0000-7000-8000-00000000e003', 'workshop', '[TADBIR NOMI]', '[TAVSIF]', now() + interval '21 days', '[JOY]')
ON CONFLICT (id) DO NOTHING;

-- The lessons, lesson translations and docs pages above are written the way step 19 stored them;
-- readers get them through the revisions of step 21 (D-240). Adds only what is missing.
SELECT catalog.migrate_legacy_content();

COMMIT;
