/**
 * Detects legacy Prompty frontmatter (v1, and 2.0 beta names). The v2 TypeScript
 * runtime does not migrate these, so loading fails with schema errors or silently
 * drops the properties; this lets us explain why.
 * Keep in sync with packages/server/src/utils/legacy-format.ts.
 */

export interface LegacyFinding {
	/** Dotted path of the v1 property, e.g. `model.configuration`. */
	path: string;
	/** What to use instead in Prompty v2. */
	replacement: string;
}

function isRecord(value: unknown): value is Record<string, unknown> {
	return value !== null && typeof value === 'object' && !Array.isArray(value);
}

export function findLegacyProperties(frontmatter: unknown): LegacyFinding[] {
	if (!isRecord(frontmatter)) {return [];}
	const findings: LegacyFinding[] = [];
	const add = (path: string, replacement: string) => findings.push({ path, replacement });

	const model = frontmatter.model;
	if (isRecord(model)) {
		if ('configuration' in model) {add('model.configuration', 'model.connection (plus model.provider and model.id)');}
		if ('parameters' in model) {add('model.parameters', 'model.options (max_tokens → maxOutputTokens, top_p → topP, …)');}
		if ('api' in model) {add('model.api', 'model.apiType');}
	}

	const inputs = frontmatter.inputs;
	if (isRecord(inputs) && !('properties' in inputs)) {
		for (const [name, prop] of Object.entries(inputs)) {
			if (!isRecord(prop) || 'kind' in prop) {continue;}
			if ('type' in prop) {add(`inputs.${name}.type`, `inputs.${name}.kind`);}
			if ('sample' in prop) {add(`inputs.${name}.sample`, `inputs.${name}.default`);}
		}
	}

	// 2.0 beta wrapped properties in `properties:`; an input literally named
	// "properties" would carry its own `kind`.
	for (const key of ['inputs', 'outputs']) {
		const section = frontmatter[key];
		const wrapped = isRecord(section) ? section.properties : undefined;
		if (Array.isArray(wrapped) || (isRecord(wrapped) && !('kind' in wrapped))) {
			add(`${key}.properties`, `the properties listed directly under ${key}`);
		}
	}

	for (const key of ['authors', 'tags', 'version']) {
		if (key in frontmatter) {add(key, `metadata.${key}`);}
	}

	const template = frontmatter.template;
	if (typeof template === 'string') {
		add('template', `template: { format: { kind: ${template} }, parser: { kind: prompty } }`);
	} else if (isRecord(template) && 'type' in template) {
		add('template.type', 'template.format.kind');
	}

	if ('sample' in frontmatter) {add('sample', 'default values on inputs');}
	// 2.0 beta names: the runtime ignores these, so inputs/outputs silently disappear.
	if ('inputSchema' in frontmatter) {add('inputSchema', 'inputs');}
	if ('outputSchema' in frontmatter) {add('outputSchema', 'outputs');}

	return findings;
}

export function legacyFormatHint(findings: LegacyFinding[]): string {
	const lines = findings.map(f => `  ${f.path} → ${f.replacement}`);
	return `This file uses legacy Prompty frontmatter (v1 or 2.0 beta), which Prompty 2 does not load. Update:\n${lines.join('\n')}`;
}
