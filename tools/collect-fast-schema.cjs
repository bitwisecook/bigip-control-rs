#!/usr/bin/env node
// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Makes one JSON Schema of F5 Application Services Templates (FAST), for
// import-document-schema.py: the API from docs/openapi.yml, and the parameters
// of each template that F5 supplies.
//
// usage: node collect-fast-schema.cjs MODULES REPOSITORY
//
// MODULES is a directory with node_modules/@f5devcentral/f5-fast-core.
// REPOSITORY is a checkout of F5Networks/f5-appsvcs-templates.

"use strict";

const fs = require("node:fs");
const path = require("node:path");
const { createRequire } = require("node:module");

const PREFIX = "#/definitions/";
// FAST reads the objects of BIG-IP from this path, and the kind has another name.
const KINDS = { "asm/policies": "asm/policy" };

/** The type of a parameter, with the forms that only the page of FAST uses changed. */
function parameter(schema, definitions) {
  if (Array.isArray(schema)) {
    return schema.map((one) => parameter(one, definitions));
  }
  if (schema === null || typeof schema !== "object") {
    return schema;
  }
  if (schema.$ref) {
    const name = schema.$ref.replace(PREFIX, "");
    if (!definitions[name]) {
      throw new Error(`unexpected reference ${schema.$ref}`);
    }
    const { $ref: _, ...own } = schema;
    return parameter({ ...definitions[name], ...own }, definitions);
  }
  const addresses = (schema.oneOf ?? []).map((one) => one.title ?? "");
  if (addresses.length === 2 && addresses.every((title) => /^IPv[46] Address$/.test(title))) {
    const { oneOf: _, ...own } = schema;
    return { ...own, format: "f5ip" };
  }
  const { definitions: _, enumFromBigip: source, ...rest } = schema;
  if (rest.properties?.["."]) {
    // `{{ . }}` in a template is the text of the section around it.
    const { ".": _dot, ...named } = rest.properties;
    rest.properties = named;
  }
  if (rest.properties && rest.anyOf) {
    // A part of a template that applies only for some values of the others.
    const parts = rest.anyOf.filter((part) => part.properties || part.allOf);
    rest.allOf = [...(rest.allOf ?? []), ...parts.map((part) => ({ if: {}, then: part }))];
    delete rest.anyOf;
  }
  const made = Object.fromEntries(
    Object.entries(rest).map(([name, value]) => [
      name,
      name === "default" ? value : parameter(value, definitions),
    ]),
  );
  if (source) {
    const paths = [source.path ?? source].flat();
    const data = paths.map((one) => `list ${(KINDS[one] ?? one).replaceAll("/", " ")}`);
    made.f5PostProcess = { tag: "bigComponent", data };
  }
  return made;
}

/** Each definition of a template, also those of the parts that it includes. */
function definitionsOf(schema) {
  const parts = [...(schema.allOf ?? []), ...(schema.anyOf ?? []), ...(schema.oneOf ?? [])];
  return Object.assign({}, ...parts.map(definitionsOf), schema.definitions);
}

async function main([modules, repository]) {
  const load = createRequire(path.resolve(modules, "index.js"));
  const fast = load("@f5devcentral/f5-fast-core");
  const yaml = load("js-yaml");

  const api = yaml.load(fs.readFileSync(path.join(repository, "docs/openapi.yml"), "utf8"));
  const text = JSON.stringify(api.components.schemas);
  const definitions = JSON.parse(text.replaceAll("#/components/schemas/", PREFIX));

  const provider = new fast.FsTemplateProvider(path.join(repository, "templates"));
  const names = (await provider.list()).filter((name) => !path.basename(name).startsWith("_"));
  const templates = [];
  for (const name of names.sort()) {
    const schema = (await provider.fetch(name)).getParametersSchema();
    const own = `${path.basename(name)}_parameters`;
    if (definitions[own]) {
      throw new Error(`two templates have the name ${path.basename(name)}`);
    }
    definitions[own] = parameter(schema, definitionsOf(schema));
    templates.push([name, PREFIX + own]);
  }

  // Each block with the name of a template also has the parameters of it.
  const message = definitions.FastApplicationResponse.properties.message.items;
  const inAs3 = definitions.FastAs3App.properties.constants.properties.fast;
  for (const [block, by, property] of [
    [definitions.FastApplicationDefinition, "name", "parameters"],
    [definitions.Task, "name", "parameters"],
    [message, "name", "parameters"],
    [definitions.FastApplication, "template", "view"],
    [inAs3, "template", "view"],
  ]) {
    block.properties[by] = { anyOf: [{ enum: names }, { type: "string" }] };
    block.allOf = templates.map(([name, $ref]) => ({
      if: { properties: { [by]: { const: name } } },
      then: { properties: { [property]: { $ref } } },
    }));
  }

  // The bodies that the API describes only at their calls.
  const { schema } = api.paths["/templatesets"].post.requestBody.content["application/json"];
  definitions.FastTemplateSetRequest = {
    type: "object",
    properties: Object.assign({}, ...schema.oneOf.map((one) => one.properties)),
  };

  process.stdout.write(`${JSON.stringify({ definitions }, null, 1)}\n`);
}

main(process.argv.slice(2)).catch((error) => {
  console.error(error.message);
  process.exitCode = 1;
});
