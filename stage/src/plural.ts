/**
 * Plural forms through `Intl.PluralRules`, for the languages whose plurals a
 * ternary cannot say: Arabic has six categories (zero, one, two, few, many,
 * other), Hebrew has one, two and other. Chinese, Japanese and Korean have no
 * plural (`other` only) and need no helper. A missing category falls back to
 * `other`.
 *
 *     plural('ar', n, {zero: '…', one: '…', two: '…', few: `${n} …`, many: `${n} …`, other: `${n} …`})
 */
export type PluralForms = Partial<Record<Intl.LDMLPluralRule, string>> & {other: string};

const rules = new Map<string, Intl.PluralRules>();

export function plural(lang: string, n: number, forms: PluralForms): string {
  let r = rules.get(lang);
  if (!r) {
    r = new Intl.PluralRules(lang);
    rules.set(lang, r);
  }
  return forms[r.select(n)] ?? forms.other;
}
