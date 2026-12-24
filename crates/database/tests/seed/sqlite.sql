DROP VIEW IF EXISTS active_users; DROP TABLE IF EXISTS orders; DROP TABLE IF EXISTS users; DROP TABLE IF EXISTS logs;
CREATE TABLE users (id INTEGER PRIMARY KEY AUTOINCREMENT, name VARCHAR NOT NULL, email VARCHAR NOT NULL UNIQUE, bio TEXT, avatar BLOB, score NUMERIC, is_admin TINYINT(1) NOT NULL DEFAULT 0, created_at DATETIME);
CREATE TABLE orders (id INTEGER PRIMARY KEY AUTOINCREMENT, user_id INTEGER NOT NULL REFERENCES users (id), total NUMERIC NOT NULL, tax NUMERIC GENERATED ALWAYS AS (total * 0.19) STORED, note VARCHAR);
CREATE TABLE logs (message VARCHAR NOT NULL);
INSERT INTO logs VALUES ('no key here');
CREATE VIEW active_users AS SELECT id, name FROM users WHERE is_admin = 0;
WITH RECURSIVE n(g) AS (SELECT 1 UNION ALL SELECT g + 1 FROM n WHERE g < 1200)
INSERT INTO users (name, email, bio, avatar, score, is_admin, created_at)
SELECT 'User ' || g, 'user' || g || '@example.com',
 CASE WHEN g % 7 = 0 THEN replace(hex(zeroblob(600)), '00', 'Long ') WHEN g % 5 = 0 THEN NULL ELSE 'Bio of user ' || g END,
 CASE WHEN g % 3 = 0 THEN zeroblob(1024) END, g / 10.0, g % 2, '2024-02-15 10:52:27' FROM n;
INSERT INTO orders (user_id, total) SELECT id, id * 1.5 FROM users WHERE id <= 50;
