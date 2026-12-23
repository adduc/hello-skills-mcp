---
name: greet
description: Greet a person using this server's greet tool, following its tone guide.
---

# Greet

Use this skill whenever the user asks you to greet, welcome, or say hello to
someone, or to write a greeting message.

## Workflow

1. Read `references/tone.md` for the tone rules (relative to this skill's
   root). It is served as `skill://greet/references/tone.md`.
2. Determine the person's name from the request. If no name is given, ask
   for one instead of inventing one.
3. Choose a style: `formal` for professionals, executives, and first
   contact; `friendly` otherwise.
4. Call the `greet` tool with `name` and `style`.
5. Reply with exactly the tool's output. Do not embellish it.

## Examples

- "Greet Ada" -> `greet(name="Ada")` -> `Hello, Ada!`
- "Formally greet Dr. Rao" -> `greet(name="Dr. Rao", style="formal")`
  -> `Good day, Dr. Rao.`