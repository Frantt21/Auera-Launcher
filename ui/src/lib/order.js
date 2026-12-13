export function orderByIds(list, order = []) {
  const rank = new Map(order.map((id, index) => [id, index]));
  const end = Number.MAX_SAFE_INTEGER;
  return [...list].sort(
    (a, b) => (rank.get(a.id) ?? end) - (rank.get(b.id) ?? end)
  );
}

export function moveRelative(ids, dragId, targetId, after) {
  const from = ids.indexOf(dragId);
  if (from < 0 || dragId === targetId) return ids;
  const next = [...ids];
  next.splice(from, 1);
  const target = next.indexOf(targetId);
  if (target < 0) return ids;
  next.splice(after ? target + 1 : target, 0, dragId);
  return next;
}
