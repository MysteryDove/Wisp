export type RouterModel = { id: string; name: string };
export type RouterCatalog = { stt: RouterModel[]; assist: RouterModel[] };
export type RouterKind = keyof RouterCatalog;

// Match a combination of provider, name and model ID, in any order.
export function searchRouterModels(rows: RouterModel[], query: string) {
  const words = query.trim().toLowerCase().split(/\s+/);
  return rows.filter(({ id, name }) => {
    const target = (id + " " + name).toLowerCase();
    return words.every(word => target.includes(word));
  });
}
