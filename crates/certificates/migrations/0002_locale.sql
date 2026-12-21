-- Step 19 (D-205): the language the learner had chosen when the certificate was issued. The PDF's
-- wording is printed in it; like the holder's name and the course title, it does not change
-- afterwards. Certificates issued before step 19 were printed in Uzbek.
ALTER TABLE certificates.certificates
    ADD COLUMN locale text NOT NULL DEFAULT 'uz' CHECK (locale IN ('uz', 'ru', 'en'));
