export async function addOrder(orders: D1Database, cents: number): Promise<number | null> {
  await orders.exec('CREATE TABLE IF NOT EXISTS orders (cents INTEGER NOT NULL)');
  await orders.prepare('INSERT INTO orders (cents) VALUES (?)').bind(cents - 1).run();
  return orders.prepare('SELECT sum(cents) AS total FROM orders').first<number>('total');
}
