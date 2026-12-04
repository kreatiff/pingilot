import { describe, expect, it } from 'vitest';
import type { RecipeSummary, ServiceSummary } from './api';
import { cardSubline, categoriesOf, categoryOf, countByRecipe, filterRecipes } from './catalog';

const recipe = (id: string, name: string): RecipeSummary => ({
  id, name, iconSvg: '', serviceUrl: '', hasTeamId: false, urlInputPrefix: null,
  urlInputSuffix: null, hasCustomUrl: false,
});
const recipes = [recipe('whatsapp', 'WhatsApp'), recipe('gmail', 'Gmail'), recipe('slack', 'Slack'), recipe('mine', 'Mine')];

describe('catalog', () => {
  it('categorises bundled recipes and falls back to Other', () => {
    expect(categoryOf('gmail')).toBe('Email');
    expect(categoryOf('mine')).toBe('Other');
    expect(categoryOf('custom')).toBe('Custom');
  });
  it('lists the present categories sorted', () => {
    expect(categoriesOf(recipes)).toEqual(['Email', 'Messaging', 'Other', 'Team chat']);
  });
  it('filters by text and category', () => {
    expect(filterRecipes(recipes, 'SLA', null).map((r) => r.id)).toEqual(['slack']);
    expect(filterRecipes(recipes, '', 'Email').map((r) => r.id)).toEqual(['gmail']);
    expect(filterRecipes(recipes, 'gmail', 'Messaging')).toEqual([]);
    expect(filterRecipes(recipes, '  ', null)).toHaveLength(4);
  });
  it('counts existing services per recipe', () => {
    const s = (recipeId: string) => ({ recipeId }) as ServiceSummary;
    const m = countByRecipe([s('gmail'), s('gmail'), s('slack')]);
    expect(m.get('gmail')).toBe(2);
    expect(m.get('whatsapp')).toBeUndefined();
  });
  it('writes the card subline', () => {
    expect(cardSubline('Email', 2)).toBe('Email · 2 added');
    expect(cardSubline('Email', 0)).toBe('Email');
  });
});
