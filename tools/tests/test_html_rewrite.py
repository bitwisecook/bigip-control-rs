# Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
# SPDX-License-Identifier: MIT

"""Tests of the HTML changes of the documentation tools."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

import html_rewrite  # noqa: E402


class LinksTest(unittest.TestCase):
    def test_a_changed_link_writes_only_its_tag_again(self):
        page = '<p>x</p>\n<a class=k href="a&amp;b.md#t">A</a> <img src="i.png"/> <a href="keep">B</a>'
        seen = []

        def change(attr, value):
            seen.append((attr, value))
            return None if value == "keep" else value.replace(".md", ".html")

        out = html_rewrite.links(page, change)
        self.assertEqual(
            out,
            '<p>x</p>\n<a class="k" href="a&amp;b.html#t">A</a> <img src="i.png"/> <a href="keep">B</a>',
        )
        self.assertEqual(seen, [("href", "a&b.md#t"), ("src", "i.png"), ("href", "keep")])

    def test_link_titles_preserve_existing_titles_and_escape_definitions(self):
        page = (
            '<a href="glossary.html#term-Run">Run</a> '
            '<a href="glossary.html#term-Observation" title="Existing">Observation</a> '
            '<a href="other.html">Other</a>'
        )
        definitions = {
            "glossary.html#term-Run": 'A record with an "admitted" state & a result.',
            "glossary.html#term-Observation": "Replacement",
        }
        revised = html_rewrite.link_titles(page, definitions.get)
        self.assertEqual(
            revised,
            '<a href="glossary.html#term-Run" title="A record with an &quot;admitted&quot; state &amp; a result.">Run</a> '
            '<a href="glossary.html#term-Observation" title="Existing">Observation</a> '
            '<a href="other.html">Other</a>',
        )
        self.assertEqual(html_rewrite.link_titles(revised, definitions.get), revised)


class ElementsTest(unittest.TestCase):
    def test_replace_gives_the_decoded_text(self):
        page = '<pre class="doctools_example">set a &lt;b&gt;\n</pre><pre>other</pre>'
        out = html_rewrite.replace(page, "pre", "doctools_example", lambda code: f"[{code}]")
        self.assertEqual(out, "[set a <b>\n]<pre>other</pre>")

    def test_unwrap_keeps_the_content(self):
        page = '<span class="k">if</span><span class="w"> \n</span><span class="n">x</span>'
        self.assertEqual(
            html_rewrite.unwrap(page, "span", "w"),
            '<span class="k">if</span> \n<span class="n">x</span>',
        )

    def test_add_id_names_a_term_from_its_tags(self):
        page = '<dt><a name="3"><b class="cmd">dev</b> <b class="method">load</b></a></dt><dt>plain</dt>'

        def choose(tags):
            return next((text for tag, attrs, text in tags if attrs.get("class") == "method"), None)

        self.assertEqual(
            html_rewrite.add_id(page, "dt", choose),
            '<dt id="load"><a name="3"><b class="cmd">dev</b> <b class="method">load</b></a></dt><dt>plain</dt>',
        )


if __name__ == "__main__":
    unittest.main()
