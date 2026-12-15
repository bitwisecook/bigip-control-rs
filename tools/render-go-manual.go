// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Extract Go documentation using the standard library's go/doc renderer.
package main

import (
	"bytes"
	"encoding/json"
	"go/ast"
	"go/doc"
	"go/doc/comment"
	"go/format"
	"go/parser"
	"go/token"
	"log"
	"os"
	"path/filepath"
	"strings"
)

type entry struct {
	Name        string
	HTML        string
	Declaration string
}

type page struct {
	Entry   entry
	Members []entry
}

func load(source, path string) (map[string]page, error) {
	fileSet := token.NewFileSet()
	files := []*ast.File{}
	entries, err := os.ReadDir(source)
	if err != nil {
		return nil, err
	}
	for _, entry := range entries {
		name := entry.Name()
		if !strings.HasSuffix(name, ".go") || strings.HasSuffix(name, "_test.go") {
			continue
		}
		file, err := parser.ParseFile(fileSet, filepath.Join(source, name), nil, parser.ParseComments)
		if err != nil {
			return nil, err
		}
		files = append(files, file)
	}
	pkg, err := doc.NewFromFiles(fileSet, files, path)
	if err != nil {
		return nil, err
	}
	locations := make(map[string]string)
	for _, data := range pkg.Types {
		locations[data.Name] = data.Name + ".html"
		for _, method := range data.Methods {
			locations[data.Name+"."+method.Name] = data.Name + ".html#" + method.Name
		}
		for _, constructor := range data.Funcs {
			locations[constructor.Name] = data.Name + ".html#" + constructor.Name
		}
	}
	for _, function := range pkg.Funcs {
		locations[function.Name] = "index.html#" + function.Name
	}
	printer := comment.Printer{DocLinkURL: func(link *comment.DocLink) string {
		if link.ImportPath != "" && link.ImportPath != path {
			return "https://pkg.go.dev/" + link.ImportPath + "#" + link.Name
		}
		key := link.Name
		if link.Recv != "" {
			key = link.Recv + "." + key
		}
		return locations[key]
	}}
	commentParser := pkg.Parser()
	makeEntry := func(name, text string, declaration ast.Node) entry {
		var signature bytes.Buffer
		if declaration != nil {
			if err := format.Node(&signature, fileSet, declaration); err != nil {
				log.Fatal(err)
			}
		}
		return entry{name, string(printer.HTML(commentParser.Parse(text))), signature.String()}
	}
	functionEntry := func(function *doc.Func) entry {
		declaration := *function.Decl
		declaration.Body, declaration.Doc = nil, nil
		return makeEntry(function.Name, function.Doc, &declaration)
	}
	memberEntries := func(values []*doc.Value) []entry {
		result := make([]entry, 0, len(values))
		for _, value := range values {
			declaration := *value.Decl
			declaration.Doc = nil
			result = append(result, makeEntry(value.Names[0], value.Doc, &declaration))
		}
		return result
	}
	index := page{Entry: makeEntry("BIG-IP Go bindings", pkg.Doc, nil)}
	index.Members = append(memberEntries(pkg.Consts), memberEntries(pkg.Vars)...)
	for _, function := range pkg.Funcs {
		index.Members = append(index.Members, functionEntry(function))
	}
	pages := map[string]page{"index": index}
	for _, data := range pkg.Types {
		declaration := *data.Decl
		declaration.Doc = nil
		typePage := page{Entry: makeEntry(data.Name, data.Doc, &declaration)}
		typePage.Members = append(memberEntries(data.Consts), memberEntries(data.Vars)...)
		for _, spec := range declaration.Specs {
			structType, ok := spec.(*ast.TypeSpec).Type.(*ast.StructType)
			if !ok {
				continue
			}
			for _, field := range structType.Fields.List {
				for _, name := range field.Names {
					if !name.IsExported() {
						continue
					}
					documentation := field.Doc
					if documentation == nil {
						documentation = field.Comment
					}
					fieldEntry := makeEntry(name.Name, documentation.Text(), field.Type)
					fieldEntry.Declaration = name.Name + " " + fieldEntry.Declaration
					typePage.Members = append(typePage.Members, fieldEntry)
				}
			}
		}
		for _, function := range data.Funcs {
			typePage.Members = append(typePage.Members, functionEntry(function))
		}
		for _, method := range data.Methods {
			typePage.Members = append(typePage.Members, functionEntry(method))
		}
		pages[data.Name] = typePage
	}
	return pages, nil
}

func main() {
	if len(os.Args) != 2 {
		log.Fatal("usage: render-go-manual GO_PACKAGE_DIRECTORY")
	}
	pages, err := load(os.Args[1], "github.com/bitwisecook/bigip-control-rs/bindings/go")
	if err != nil {
		log.Fatal(err)
	}
	if err := json.NewEncoder(os.Stdout).Encode(pages); err != nil {
		log.Fatal(err)
	}
}
