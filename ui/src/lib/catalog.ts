// Pure helpers for the Add service catalog screen.
import type { RecipeSummary, ServiceSummary } from './api';

/** Recipes carry no category, so the bundled ones are grouped here; anything else is "Other". */
const CATEGORY_BY_RECIPE: Record<string, string> = {
  whatsapp: 'Messaging',
  telegram: 'Messaging',
  discord: 'Messaging',
  messenger: 'Messaging',
  slack: 'Team chat',
  msteams: 'Team chat',
  googlechat: 'Team chat',
  gmail: 'Email',
  outlook: 'Email',
  googlecalendar: 'Calendar',
};

export const CUSTOM_CATEGORY = 'Custom';

export function categoryOf(recipeId: string): string {
  return recipeId === 'custom' ? CUSTOM_CATEGORY : (CATEGORY_BY_RECIPE[recipeId] ?? 'Other');
}

/** The categories present in the catalog, sorted; Custom is not a filter. */
export function categoriesOf(recipes: RecipeSummary[]): string[] {
  return [...new Set(recipes.map((r) => categoryOf(r.id)))].sort((a, b) => a.localeCompare(b));
}

/** How many services of each recipe already exist, across every workspace. */
export function countByRecipe(services: ServiceSummary[]): Map<string, number> {
  const counts = new Map<string, number>();
  for (const s of services) counts.set(s.recipeId, (counts.get(s.recipeId) ?? 0) + 1);
  return counts;
}

/** Recipes whose name or id contains `query`, in `category` (null = all). Order is kept. */
export function filterRecipes(
  recipes: RecipeSummary[],
  query: string,
  category: string | null,
): RecipeSummary[] {
  const q = query.trim().toLowerCase();
  return recipes.filter(
    (r) =>
      (category === null || categoryOf(r.id) === category) &&
      (!q || r.name.toLowerCase().includes(q) || r.id.toLowerCase().includes(q)),
  );
}

/** "Messaging · 1 added", or just the category when none are added. */
export function cardSubline(category: string, added: number): string {
  return added > 0 ? `${category} · ${added} added` : category;
}
