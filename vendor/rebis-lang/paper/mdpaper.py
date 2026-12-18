#!/usr/bin/env python3
"""The markdown subset both papers are written in.

Deliberately small: headings, paragraphs, lists, fenced code, links, inline
emphasis and code, a `[[FIGURE:file|caption]]` directive, and pipe tables. It is
not a general converter and does not need to be — the
inputs are files in this repository, checked by the same build that renders
them.

Shared so the two papers cannot drift into different dialects of the same
notation, which is the failure this file exists to prevent.
"""
import html
import re


def inline(s):
    s = html.escape(s)
    s = re.sub(r'`([^`]+)`', r'<code>\1</code>', s)
    s = re.sub(r'\*\*([^*]+)\*\*', r'<strong>\1</strong>', s)
    s = re.sub(r'\*([^*]+)\*', r'<em>\1</em>', s)
    s = re.sub(r'\[([^]]+)\]\(([^)]+)\)', r'<a href="\2">\1</a>', s)
    return s


# A `|---|:--:|---|` alignment row: the separator between a pipe table's
# header and its body. Matched so it can be dropped rather than rendered.
SEPARATOR = re.compile(r'^\|[\s:|-]+\|?$')


def _cells(line):
    """The cells of one pipe-table row, without the outer pipes."""
    return [c.strip() for c in line.strip().strip('|').split('|')]


def markdown(text):
    out=[]; para=[]; code=[]; in_code=False; list_kind=None; table=[]
    def flush_para():
        nonlocal para
        if para: out.append('<p>'+inline(' '.join(x.strip() for x in para))+'</p>'); para=[]
    def close_list():
        nonlocal list_kind
        if list_kind: out.append(f'</{list_kind}>'); list_kind=None
    def flush_table():
        """Render buffered pipe rows as a real table.

        A row of dashes marks the row above it as the header; without one
        every row is a body row. Cells go through `inline`, so a table may
        use the same code and emphasis spans the surrounding prose does.
        """
        nonlocal table
        if not table: return
        header, body = None, table
        for i, row in enumerate(table):
            if SEPARATOR.match(row) and i == 1:
                header, body = table[0], table[2:]
                break
        rows = ['<table>']
        if header is not None:
            rows.append('<thead><tr>' + ''.join(
                '<th>'+inline(c)+'</th>' for c in _cells(header)) + '</tr></thead>')
        rows.append('<tbody>')
        for row in body:
            if SEPARATOR.match(row): continue
            rows.append('<tr>' + ''.join(
                '<td>'+inline(c)+'</td>' for c in _cells(row)) + '</tr>')
        rows.append('</tbody></table>')
        out.append(''.join(rows)); table=[]
    for line in text.splitlines():
        figure = re.match(r'^\[\[FIGURE:([^|\]]+)\|(.+)\]\]$', line)
        if figure and not in_code:
            flush_para(); close_list(); flush_table()
            filename, caption = figure.groups()
            out.append('<figure class="full"><img src="assets/'+html.escape(filename, quote=True)+'" alt=""><figcaption>'+inline(caption)+'</figcaption></figure>')
            continue
        if line.startswith('```'):
            flush_para(); close_list(); flush_table()
            if in_code:
                out.append('<pre><code>'+html.escape('\n'.join(code))+'</code></pre>'); code=[]; in_code=False
            else: in_code=True
            continue
        if in_code: code.append(line); continue
        m=re.match(r'^(#{1,4})\s+(.*)',line)
        if m:
            flush_para(); close_list(); flush_table(); n=len(m.group(1)); out.append(f'<h{n}>{inline(m.group(2))}</h{n}>'); continue
        if re.match(r'^[-*]\s+',line):
            flush_para()
            if list_kind!='ul': close_list(); out.append('<ul>'); list_kind='ul'
            out.append('<li>'+inline(re.sub(r'^[-*]\s+','',line))+'</li>'); continue
        if re.match(r'^\d+\.\s+',line):
            flush_para()
            if list_kind!='ol': close_list(); out.append('<ol>'); list_kind='ol'
            out.append('<li>'+inline(re.sub(r'^\d+\.\s+','',line))+'</li>'); continue
        if line.startswith('|'):
            flush_para(); close_list(); table.append(line); continue
        if not line.strip(): flush_para(); close_list(); flush_table(); continue
        para.append(line)
    flush_para(); close_list(); flush_table()
    return '\n'.join(out)
