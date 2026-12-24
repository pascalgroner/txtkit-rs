-- Shop schema; run once.
CREATE TABLE customers (
    id          INTEGER PRIMARY KEY,
    name        VARCHAR(100) NOT NULL,   -- full name; may contain ';'
    note        VARCHAR(200) DEFAULT 'n/a -- not set; see /* docs */',
    created_at  TIMESTAMP DEFAULT CURRENT_TIMESTAMP
);

/* Orders reference customers.
   One row per order. */
CREATE TABLE orders (
    id           INTEGER PRIMARY KEY,
    customer_id  INTEGER REFERENCES customers (id),
    total        NUMERIC(10, 2) CHECK (total >= 0),
    status       VARCHAR(20) DEFAULT 'it''s new'
);

CREATE INDEX idx_orders_customer ON orders (customer_id);
INSERT INTO customers (id, name) VALUES (1, 'Ann Keller'), (2, 'Bob; Meier');
