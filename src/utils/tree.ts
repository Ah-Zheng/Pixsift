/** 把相對路徑清單組成資料夾樹，設定頁與報告頁共用。 */
export interface TreeNode<T> {
  id: string; // 完整相對路徑
  name: string;
  children?: TreeNode<T>[];
  item?: T;
}

export function buildTree<T>(items: T[], pathOf: (t: T) => string): TreeNode<T>[] {
  const root: TreeNode<T> = { id: "", name: "", children: [] };
  for (const item of items) {
    const parts = pathOf(item).split("/");
    let node = root;
    parts.forEach((part, i) => {
      const id = parts.slice(0, i + 1).join("/");
      const isLeaf = i === parts.length - 1;
      // 葉節點不合併：同一張圖選兩種格式時會有兩筆同路徑的結果
      let child = isLeaf ? undefined : node.children!.find((c) => c.name === part && !!c.children);
      if (!child) {
        child = isLeaf ? { id, name: part, item } : { id, name: part, children: [] };
        node.children!.push(child);
      }
      node = child;
    });
  }
  // 資料夾排在檔案前面
  const sort = (nodes: TreeNode<T>[]) => {
    nodes.sort((a, b) => Number(!a.children) - Number(!b.children));
    nodes.forEach((n) => n.children && sort(n.children));
  };
  sort(root.children!);
  return root.children!;
}

export function leaves<T>(node: TreeNode<T>): T[] {
  if (node.item !== undefined) return [node.item];
  return (node.children ?? []).flatMap(leaves);
}

export function folderIds<T>(nodes: TreeNode<T>[]): string[] {
  return nodes.flatMap((n) => (n.children ? [n.id, ...folderIds(n.children)] : []));
}

export interface FlatRow<T> {
  node: TreeNode<T>;
  depth: number;
  open: boolean;
}

/** 依收合狀態攤平成表格列。 */
export function flatten<T>(nodes: TreeNode<T>[], collapsed: Set<string>, depth = 0, out: FlatRow<T>[] = []): FlatRow<T>[] {
  for (const node of nodes) {
    const open = !collapsed.has(node.id);
    out.push({ node, depth, open });
    if (node.children && open) flatten(node.children, collapsed, depth + 1, out);
  }
  return out;
}
