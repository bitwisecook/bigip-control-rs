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
| Examples | Short snippets that show the item in use. A link to the relevant part of a complete runnable script. Link code symbols to their definitions. |
| Next use | Links to the relevant manual, design and adjacent operations. Name the task each link helps the reader complete. |

Keep the page short. Retain the definition and the facts that affect the
reader's choice. Link to the shared contract for details. Omit a section when
it has no information for the reader.

Show the parent topic and the current page in the navigation. Link to the
adjacent steps in the flow where they apply. A diagram should show where the
reader is, which part supplies the input and which part receives the result.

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

## Snippets and complete examples

Use a short snippet beside the field or method it explains. Show a second
snippet when a different use has a different result, effect or prerequisite.
Link to the complete example for setup and surrounding steps.

Provide complete runnable scripts for the workflows that the reference and
manual describe. Give the run command, starting data and expected result.
Keep each script in one source file. When several pages use the same script,
render it from that file or link to its page. Each reference page identifies
the relevant call or lines and explains what that item does there.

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

## Errors and execution diagrams

Give each language an errors guide. Show the native exception or error value,
its structured fields and the action the caller can take. Distinguish a
preview blocker from an admitted run with an uncertain result. Show enough
delivery evidence to decide whether to retry, inspect or recover. Explain
what a timeout or cancellation stops. Use examples that a reader can run.

Use a state diagram to show the states, the condition for each transition
and the evidence that confirms it. Keep proposed edits separate from durable
runs and device state. Show the paths for a refusal, an uncertain response,
recovery and revert.

Use a time-sequence diagram to show who calls whom and in what order. Include
application configuration, planning, orchestration, the estate, the adaptor,
the driver, the transport and the device. Mark journal admission, the first
point where a device change can occur, and the readback. Divide a long
sequence into linked views so that each view has a clear task.

## Application and estate definitions

Give the application and the estate their own detailed pages. Start each
page with its purpose and the input the programmer must supply. Link to the
other page where its definition affects a decision.

Follow one complete example through component references, placement and
planning. Show the resulting object names, kinds, partitions or folders, and
the BIG-IP device that owns or reads each object. In a pair, identify the
writer and the receiving peer. Identify DNS objects and their authority
where the example publishes a name.

Cover native workloads, classic iApps, iApps LX, the BIG-IP Declarative API
and AS3. Show each workload's input, prerequisites, placement, ownership,
change and readback. Explain which native objects the engine can identify
and how the application can be retired or recovered. Label facts that the
available evidence cannot establish.

Combine a linked topology and object-to-device table with an animated
timeline. Let the reader step through phases at their own pace. Give each
phase a fragment link and a short text explanation. Provide the full
sequence as a static view for offline reading and reduced-motion use.

## Getting Started

Each language manual needs two guides. Use the same scenarios across languages.
Keep the code and public names native to the language.

1. **Configure an HTTPS listener with the adaptor.** Show how the virtual server
   refers to a pool and a client SSL profile. Show how the profile uses the
   certificate and key. Create the objects, read them back, change the
   configuration and verify the change. Delete only the objects and assets
   that the example owns. Show the dependency order.
2. **Deploy an application to an estate.** Show the HA LTM writer and peer and
   the GTM participant. Identify where the application runs and where DNS
   publication occurs. Show the preview, checked deployment and verification.
   Explain the readiness and convergence conditions that permit publication.
   Show how to retire the application.

Start with a linked topology diagram. Give a complete script with starting
data, a run command and expected results. Use short excerpts beside the
decisions they explain. State what runs in a fixture and what a connected
run requires. Keep credentials and live private TLS keys out of examples.

Show the relevant object configuration as syntax-highlighted SCF. Put the
SCF in a downloadable source file and include only the relevant excerpts on
the page. Use the same names in the script, diagram and SCF. Link each excerpt
to the step that produces that configuration.

Include actual screenshots of the BIG-IP web interface and the client browser.
Show the configured objects and, for the estate, the HA and GTM views relevant
to the deployment. Show the demo page with the HTTPS address that the client
uses through the deployment. Give each figure a stable link, a caption and
a text alternative. Reuse a screenshot across languages when the example uses
the same deployment. Keep credentials, private keys and unrelated details
out of the published assets.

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

## Share material across languages

Keep language-independent contracts, definitions and diagram sources in
the shared architecture and design guides. Link to the section that explains
the behaviour. Adapt the node labels and links for each native reference when
a diagram uses public API names. Use the same diagram directly when its
labels describe system roles.

Keep the signature, call style, resource lifetime, exceptions and runnable
examples in the native manual. Explain differences where they affect the
caller. Include the shared guides, glossary and diagram assets in each
downloadable manual.

## Review a page

Check the page as a reader enters it from search or from a direct fragment.

1. Find the information needed to choose and call the API.
2. Follow the input and result to the owning layers.
3. Run the example and compare the result with the page.
4. Follow the highlighted symbols, diagram links and glossary links.
5. Check the same paths in the unpacked manual without a network connection.

Check diagram labels, lines, links and focus in both colour schemes.
For a timeline, also check its direct phase links, keyboard controls and
static view with scripts disabled.

Record coverage against the public entities in each language. An entry
counts when its applicable template sections, native example and rendered
links pass review. Give an alias or generated entry credit through the
canonical page only when the link resolves and that page identifies the
same behaviour. Use the review record
with the [delivery plan](../plan.md#acceptance-and-release).
