# Documentation page design

A programmer or agent uses a page to choose an API, use it and interpret the
result. Start with that task. Put the facts it needs on the page. Link to the
page that defines each shared rule.

## Reference page

Use this order. Use headings that name the type, action or result.

| Position | What the reader needs |
| --- | --- |
| Purpose | What this type or operation represents. When to use it. Which part of the system owns it. |
| Definition | The import, signature, fields and return type. Put default values and constraints beside the inputs they affect. Link types and fields to their definitions. |
| System context | What supplies the input. What receives the result. Where the operation sits in the execution flow. Show the relevant links in a small diagram. |
| Operation and result | What the operation reads, records or changes. When the result is ready. How to recognise refusal or an uncertain result. Put these details beside each method. |
| Worked example | A task with a starting state, runnable code and a result the reader can check. Link the code symbols to their definitions. |
| Next use | Links to the relevant manual, design and adjacent operations. Name the task each link helps the reader complete. |

Use shared sections for common information. Keep the definition and the
effect of each operation on its own page or fragment. Omit a section when it
has no information for the reader.

## Execution and state

Show the first point at which the operation can affect the device. Identify
who owns the state before and after that point. A local value, a device read,
a preview and an admitted run describe different stages.

For each method, include the facts that apply:

- Show `async def` for awaitable Python methods. Show a normal signature for
  blocking methods. Use `await` in the relevant example.
- Name the data the method reads. State whether it reads a device, an archive,
  a journal or data that the caller already holds.
- State the necessary starting state and the possible next states. Define the
  evidence for success. Show which result or error identifies a refusal.
- For admitted work, identify the handle that survives the caller's wait.
  Explain what timeout, cancellation and stop do. Link the exact status and
  recovery methods. Explain when the caller can submit a new request safely.

For example, the `ObservedObject` page starts with its identity and observation
fields. It explains who supplied the evidence and when that evidence applies.
The pool example shows why confirmed absence permits a proposed create and an
unknown value blocks it. A reader who needs new evidence can follow the link
to the connected preview. A reader who wants to exercise the effect can follow
the fixture rehearsal. These are separate operations.

## Guides and design

A guide starts with the task and its prerequisites. Show the path from the
starting state to the result. Give one action in each step. Tell the reader
what to inspect at the end and what to do if the result differs.

A design page names the boundary, its owner and the reason it exists. Show
how data and control cross the boundary. Identify the types, operations or
journal records that carry them. Link to the guide that exercises the design
and the reference that defines the public interface. Give the status of an
open design decision near the affected contract.

Generate reference pages from the source that defines the entity. Use the
real fields, supported operations and names. A shared example can serve a
family when it demonstrates the documented role. Show where the entity enters
that example. Explain when a catalogue entry describes a native operation
without a Python method for that operation.

## Links and terms

Give headings, examples and diagrams stable fragment links. Keep existing API
anchors. Link names in prose, highlighted code and diagram nodes to the most
specific public definition available. Use a reusable diagram source when
multiple pages show the same flow. Label the nodes with the names that readers
see in the binding. Give each diagram a text alternative.

Define each project term in the [shared glossary](../glossary.rst). Give the
meaning first. Add one short distinction when a similar term can lead to the
wrong action. Link terms at first use on a page and where the meaning controls
a decision. Use a hover where the renderer permits it. The link still opens the
definition. Use the same term for the same concept in prose, diagrams and code
comments.

Use British English and [ASD-STE100 guidance](https://www.asd-ste100.org/assets/files/ASD-STE100_ISSUE9.pdf).
Use short sentences and consistent terms. Keep the names and literal values
that appear in the software.

## Review a page

Check the page as a reader enters it from search or from a direct fragment.

1. Find the information needed to choose and call the API.
2. Follow the input and result to the owning layers.
3. Run the example and compare the result with the page.
4. Follow the highlighted symbols, diagram links and glossary links.
5. Check the same paths in the unpacked manual without a network connection.

Record which pages and generated families pass these checks. Use that record
with the [delivery plan](../plan.md#acceptance-and-release).
