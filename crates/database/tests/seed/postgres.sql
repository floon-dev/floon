DROP VIEW IF EXISTS active_users; DROP TABLE IF EXISTS orders; DROP TABLE IF EXISTS users; DROP TABLE IF EXISTS logs;
CREATE TABLE users (id BIGSERIAL PRIMARY KEY, name VARCHAR(255) NOT NULL, email VARCHAR(255) NOT NULL UNIQUE, bio TEXT, avatar BYTEA, score NUMERIC(8,2), settings JSONB, tags TEXT[], is_admin BOOLEAN NOT NULL DEFAULT false, created_at TIMESTAMP(0) WITHOUT TIME ZONE, uid UUID);
CREATE TABLE orders (id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY, user_id BIGINT NOT NULL REFERENCES users (id), total NUMERIC(10,2) NOT NULL, tax NUMERIC(10,2) GENERATED ALWAYS AS (total * 0.19) STORED, note VARCHAR(500));
CREATE TABLE logs (message VARCHAR(255) NOT NULL);
INSERT INTO logs VALUES ('no key here');
CREATE VIEW active_users AS SELECT id, name FROM users WHERE NOT is_admin;
INSERT INTO users (name,email,bio,avatar,score,settings,tags,is_admin,created_at,uid)
SELECT 'User ' || g, 'user' || g || '@example.com',
  CASE WHEN g % 7 = 0 THEN repeat('Long biography line. ', 60) WHEN g % 5 = 0 THEN NULL ELSE 'Bio of user ' || g END,
  CASE WHEN g % 3 = 0 THEN decode(repeat('ff', 1024), 'hex') END,
  g / 10.0, jsonb_build_object('n', g), ARRAY['a','b'], g % 2 = 0, '2024-02-15 10:52:27', gen_random_uuid()
FROM generate_series(1, 1200) g;
INSERT INTO orders (user_id, total) SELECT id, id * 1.5 FROM users WHERE id <= 50;
