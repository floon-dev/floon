SET SESSION max_recursive_iterations = 5000;
DROP VIEW IF EXISTS active_users; DROP TABLE IF EXISTS order_items; DROP TABLE IF EXISTS orders; DROP TABLE IF EXISTS users; DROP TABLE IF EXISTS logs;
CREATE TABLE users (id BIGINT UNSIGNED AUTO_INCREMENT PRIMARY KEY, name VARCHAR(255) NOT NULL, email VARCHAR(255) NOT NULL UNIQUE, bio TEXT NULL, avatar BLOB NULL, score DECIMAL(8,2) NULL, settings JSON NULL, is_admin TINYINT(1) NOT NULL DEFAULT 0, status ENUM('active','blocked') NOT NULL DEFAULT 'active', created_at TIMESTAMP NULL, updated_at TIMESTAMP NULL);
CREATE TABLE orders (id BIGINT UNSIGNED AUTO_INCREMENT PRIMARY KEY, user_id BIGINT UNSIGNED NOT NULL, total DECIMAL(10,2) NOT NULL, tax DECIMAL(10,2) AS (total * 0.19) STORED, note VARCHAR(500) NULL, CONSTRAINT orders_user_id_foreign FOREIGN KEY (user_id) REFERENCES users (id));
CREATE TABLE logs (message VARCHAR(255) NOT NULL);
INSERT INTO logs VALUES ('no key here');
CREATE VIEW active_users AS SELECT id, name FROM users WHERE status = 'active';
INSERT INTO users (name, email, bio, avatar, score, settings, is_admin, created_at)
WITH RECURSIVE n(g) AS (SELECT 1 UNION ALL SELECT g + 1 FROM n WHERE g < 1200)
SELECT CONCAT('User ', g), CONCAT('user', g, '@example.com'),
 CASE WHEN g % 7 = 0 THEN REPEAT('Long biography line. ', 60) WHEN g % 5 = 0 THEN NULL ELSE CONCAT('Bio of user ', g) END,
 CASE WHEN g % 3 = 0 THEN UNHEX(REPEAT('ff', 1024)) ELSE NULL END,
 g / 10, JSON_OBJECT('n', g), g % 2, '2024-02-15 10:52:27' FROM n;
INSERT INTO orders (user_id, total, note) SELECT id, id * 1.5, NULL FROM users WHERE id <= 50;
