// A strict renderer for the small part of Liquid this example uses. Not a Liquid implementation: anything it does
// not know is an error, so the preview cannot silently differ from what the templates say.
const FILTERS = {
  downcase: (value) => String(value).toLowerCase(),
  remove: (value, part) => String(value).replaceAll(part, ''),
  strip: (value) => String(value ?? '').trim(),
  split: (value, separator) => value === '' ? [] : String(value).split(separator),
  escape: (value) => String(value ?? '').replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`)
};
const fail = (what) => { throw new Error(`Unsupported Liquid: ${what}`); };
const truthy = (value) => value !== undefined && value !== null && value !== false;

function value(source, scope) {
  const text = source.trim();
  const literal = /^'([^']*)'$|^"([^"]*)"$/.exec(text);
  if (literal) return literal[1] ?? literal[2];
  if (/^\d+$/.test(text)) return Number(text);
  if (text === 'true' || text === 'false') return text === 'true';
  if (!/^[a-z_]\w*(?:\.\w+)*$/i.test(text)) fail(text);
  return text.split('.').reduce((object, key) => {
    if (object === undefined || object === null) return undefined;
    if (key === 'size') return object.length;
    if (key === 'first') return object[0];
    return object[key];
  }, scope);
}

function expression(source, scope, filters) {
  const [head, ...rest] = source.split('|');
  return rest.reduce((input, part) => {
    const [, name, argument] = /^\s*(\w+)\s*(?::\s*([\s\S]+))?$/.exec(part) ?? fail(part);
    const filter = filters[name] ?? fail(`filter ${name}`);
    return argument === undefined ? filter(input) : filter(input, value(argument, scope));
  }, value(head, scope));
}

function condition(source, scope) {
  if (/ and /.test(source) && / or /.test(source)) fail('mixed and/or');
  if (/ or /.test(source)) return source.split(' or ').some((part) => condition(part, scope));
  if (/ and /.test(source)) return source.split(' and ').every((part) => condition(part, scope));
  const [, left, operator, right] = /^\s*(\S+)(?:\s+(==|!=|contains)\s+(.+?))?\s*$/.exec(source) ?? fail(source);
  const a = value(left, scope);
  if (!operator) return truthy(a);
  if (operator === 'contains') return String(a ?? '').includes(value(right, scope));
  const equal = right === 'blank' ? !truthy(a) || String(a).trim() === '' : a === value(right, scope);
  return operator === '==' ? equal : !equal;
}

export function render(template, context, extraFilters = {}) {
  const filters = { ...FILTERS, ...extraFilters };
  const scope = { ...context };
  const source = template
    .replace(/{%-?\s*comment\s*-?%}[\s\S]*?{%-?\s*endcomment\s*-?%}/g, (block) => `${block.startsWith('{%-') ? '{%- noop' : '{% noop'} ${block.endsWith('-%}') ? '-%}' : '%}'}`)
    .replace(/{%-?\s*schema\s*-?%}[\s\S]*?{%-?\s*endschema\s*-?%}/g, '')
    .replace(/\s*({[{%])-/g, '$1')
    .replace(/-([%}]})\s*/g, '$1');
  const stack = [];
  let output = '';
  const active = () => stack.every(Boolean);
  for (const token of source.split(/({%[\s\S]*?%}|{{[\s\S]*?}})/)) {
    if (token.startsWith('{{')) {
      if (active()) output += expression(token.slice(2, -2), scope, filters) ?? '';
    } else if (token.startsWith('{%')) {
      const [, tag, rest] = /^\s*(\w+)\s*([\s\S]*)$/.exec(token.slice(2, -2)) ?? fail(token);
      if (tag === 'if') stack.push(active() && condition(rest, scope));
      else if (tag === 'endif') { if (!stack.length) fail('endif'); stack.pop(); }
      else if (tag === 'assign') {
        const [, name, assigned] = /^(\w+)\s*=\s*([\s\S]+)$/.exec(rest) ?? fail(rest);
        if (active()) scope[name] = expression(assigned, scope, filters);
      } else if (tag !== 'noop') fail(`tag ${tag}`);
    } else if (active()) output += token;
  }
  if (stack.length) throw new Error('Unclosed if');
  return output;
}
