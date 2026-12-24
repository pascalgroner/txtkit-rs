WITH recent AS (
  SELECT o.id, o.customer_id, o.total, row_number() OVER (PARTITION BY o.customer_id ORDER BY o.total DESC) AS rn
  FROM orders o
  WHERE o.created_at >= DATE '2026-01-01' AND o.status IN ('paid', 'shipped')
)
SELECT c.name, r.total, 'rank: ' || r.rn AS label -- the label
FROM recent r
JOIN customers c ON c.id = r.customer_id
LEFT JOIN regions g ON g.id = c.region_id AND g.active = 1
WHERE r.rn <= 3 AND c.name NOT LIKE '%test%'
GROUP BY c.name, r.total, r.rn
HAVING SUM(r.total) > 100
ORDER BY r.total DESC, c.name;
UPDATE orders SET status = 'archived' WHERE total = 0;
DELETE FROM orders WHERE id IN (SELECT id FROM recent WHERE rn > 3);
