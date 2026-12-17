// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

// Render the Go reference with the go/doc package.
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

const module = "github.com/bitwisecook/bigip-control-rs/bindings/go"

// pkgDoc is the documentation of one package. The folder is relative to the
// module, and is empty for the root package.
type pkgDoc struct {
	folder    string
	fileSet   *token.FileSet
	doc       *doc.Package
	locations map[string]string
}

func read(source, folder string) (*pkgDoc, error) {
	fileSet := token.NewFileSet()
	files := []*ast.File{}
	entries, err := os.ReadDir(filepath.Join(source, folder))
	if err != nil {
		return nil, err
	}
	for _, entry := range entries {
		name := entry.Name()
		if !strings.HasSuffix(name, ".go") || strings.HasSuffix(name, "_test.go") {
			continue
		}
		file, err := parser.ParseFile(fileSet, filepath.Join(source, folder, name), nil, parser.ParseComments)
		if err != nil {
			return nil, err
		}
		if file.Name.Name == "main" {
			return nil, nil
		}
		files = append(files, file)
	}
	if len(files) == 0 {
		return nil, nil
	}
	pkg, err := doc.NewFromFiles(fileSet, files, importPath(folder))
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
	return &pkgDoc{folder, fileSet, pkg, locations}, nil
}

func importPath(folder string) string {
	if folder == "" {
		return module
	}
	return module + "/" + folder
}

// prefix is the path of a page in the folder of a package, from the page that
// is in the folder from.
func prefix(from, folder string) string {
	up := ""
	if from != "" {
		up = strings.Repeat("../", strings.Count(from, "/")+1)
	}
	if folder == "" {
		return up
	}
	return up + folder + "/"
}

func load(current *pkgDoc, packages map[string]*pkgDoc) map[string]page {
	fileSet, pkg, locations, path := current.fileSet, current.doc, current.locations, importPath(current.folder)
	name := func(page string) string {
		if current.folder == "" {
			return page
		}
		return current.folder + "/" + page
	}
	printer := comment.Printer{DocLinkURL: func(link *comment.DocLink) string {
		if link.ImportPath != "" && link.ImportPath != path {
			other, found := packages[link.ImportPath]
			if !found {
				return "https://pkg.go.dev/" + link.ImportPath + "#" + link.Name
			}
			key := link.Name
			if link.Recv != "" {
				key = link.Recv + "." + key
			}
			return prefix(current.folder, other.folder) + other.locations[key]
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
	title := "BIG-IP Go bindings"
	if current.folder != "" {
		title = "Package " + current.folder
	}
	index := page{Entry: makeEntry(title, pkg.Doc, nil)}
	index.Members = append(memberEntries(pkg.Consts), memberEntries(pkg.Vars)...)
	for _, function := range pkg.Funcs {
		index.Members = append(index.Members, functionEntry(function))
	}
	pages := map[string]page{name("index"): index}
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
		pages[name(data.Name)] = typePage
	}
	return pages
}

func main() {
	if len(os.Args) != 2 {
		log.Fatal("usage: render-go-manual GO_MODULE_DIRECTORY")
	}
	source := os.Args[1]
	packages := make(map[string]*pkgDoc)
	err := filepath.WalkDir(source, func(location string, entry os.DirEntry, err error) error {
		if err != nil || !entry.IsDir() {
			return err
		}
		folder, err := filepath.Rel(source, location)
		if err != nil {
			return err
		}
		folder = filepath.ToSlash(folder)
		if folder == "." {
			folder = ""
		}
		switch entry.Name() {
		case "internal", "examples", "testdata":
			return filepath.SkipDir
		}
		current, err := read(source, folder)
		if current != nil {
			packages[importPath(folder)] = current
		}
		return err
	})
	if err != nil {
		log.Fatal(err)
	}
	pages := make(map[string]page)
	for _, current := range packages {
		for name, content := range load(current, packages) {
			pages[name] = content
		}
	}
	if err := json.NewEncoder(os.Stdout).Encode(pages); err != nil {
		log.Fatal(err)
	}
}
