.bail on
.headers off
.mode list
PRAGMA foreign_keys=ON;
BEGIN IMMEDIATE;
CREATE TEMP TABLE guard (ok INTEGER NOT NULL CHECK(ok=1));

-- Each condition selects a fixed script, never text from the database.
.once step.sql
SELECT CASE WHEN EXISTS (SELECT 1 FROM pragma_table_info('memories','main') WHERE name='confirmed_at')
    THEN '.read migrations/001-memory-status.sql' ELSE '.print Skip 001-memory-status' END;
.read step.sql

-- Compare all application objects, including constraints, indexes and triggers.
ATTACH 'expected.db' AS expected;
CREATE TEMP VIEW actual_schema AS
SELECT type,name,replace(sql,char(13),'') AS ddl FROM main.sqlite_master WHERE name NOT GLOB 'sqlite_*';
CREATE TEMP VIEW target_schema AS
SELECT type,name,replace(sql,char(13),'') AS ddl FROM expected.sqlite_master WHERE name NOT GLOB 'sqlite_*';
CREATE TEMP VIEW differences AS
SELECT 'unexpected or changed',type,name FROM (SELECT * FROM actual_schema EXCEPT SELECT * FROM target_schema)
UNION ALL
SELECT 'missing or changed',type,name FROM (SELECT * FROM target_schema EXCEPT SELECT * FROM actual_schema);
SELECT * FROM differences;
INSERT INTO guard SELECT NOT EXISTS(SELECT 1 FROM differences);
INSERT INTO guard SELECT NOT EXISTS(SELECT 1 FROM pragma_foreign_key_check);
INSERT INTO guard SELECT integrity_check='ok' FROM pragma_integrity_check;
COMMIT;
.print Schema and integrity checks passed.
