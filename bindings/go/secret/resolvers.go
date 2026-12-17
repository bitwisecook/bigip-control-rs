// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

package secret

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"os"
	"strings"
	"unicode"
	"unicode/utf8"
)

// withoutVersion refuses a lookup with a version. To ignore the version would
// write a different value without a message.
func withoutVersion(lookup SecretLookup) error {
	if lookup.Version != "" {
		return errors.New("this resolver has no versions")
	}
	return nil
}

// secretVariable returns the name of the environment variable for a secret.
func secretVariable(prefix, location string) string {
	return prefix + strings.Map(func(character rune) rune {
		switch {
		case 'a' <= character && character <= 'z':
			return character - 'a' + 'A'
		case 'A' <= character && character <= 'Z', '0' <= character && character <= '9':
			return character
		}
		return '_'
	}, location)
}

// EnvSecretResolver gets secrets from the environment variables of the program.
// The secret checkout-probe is in CHECKOUT_PROBE, and kv/shop/api#key is in
// KV_SHOP_API_KEY.
type EnvSecretResolver struct {
	// Prefix goes in front of each name, for example BIGIP_. Use one if a person
	// that you do not trust can write the tokens.
	Prefix string
}

// Resolve returns the value of the variable.
func (resolver EnvSecretResolver) Resolve(_ context.Context, lookup SecretLookup) ([]byte, error) {
	if err := withoutVersion(lookup); err != nil {
		return nil, err
	}
	value, found := os.LookupEnv(secretVariable(resolver.Prefix, lookup.Location))
	if !found {
		return nil, ErrSecretNotFound
	}
	return []byte(value), nil
}

// DotEnvSecretResolver gets secrets from a .env file. The names are the same as
// for EnvSecretResolver. It reads the file for each secret. Make sure that only
// your account can read the file.
//
// A line is NAME=value, also after export. A # starts a comment at the start of
// a line or after a space. Text in ' is used as it is. Text in " can have \n,
// \r, \t, \", \\ and \$. A $ has no special meaning, and a value is always on
// one line. The last line with a name wins.
type DotEnvSecretResolver struct {
	// Path is the path of the file. If it is empty, the resolver reads .env.
	Path string
	// Prefix goes in front of each name, for example BIGIP_.
	Prefix string
}

// Resolve returns the value from the file.
func (resolver DotEnvSecretResolver) Resolve(_ context.Context, lookup SecretLookup) ([]byte, error) {
	if err := withoutVersion(lookup); err != nil {
		return nil, err
	}
	path := resolver.Path
	if path == "" {
		path = ".env"
	}
	return findSecret(path, secretVariable(resolver.Prefix, lookup.Location), readDotEnvLine)
}

// KeyValueSecretResolver gets secrets from a file with one name=value on each
// line. It reads the file for each secret. Make sure that only your account can
// read the file.
//
// The name is the exact text of the token, for example checkout-probe or
// kv/shop/api#key. The value is all the text after the first =, without the
// spaces at its start and end. Quotes have no special meaning. An empty line and
// a line that starts with # have no effect. The last line with a name wins.
type KeyValueSecretResolver struct {
	// Path is the path of the file.
	Path string
}

// Resolve returns the value from the file.
func (resolver KeyValueSecretResolver) Resolve(_ context.Context, lookup SecretLookup) ([]byte, error) {
	if err := withoutVersion(lookup); err != nil {
		return nil, err
	}
	return findSecret(resolver.Path, lookup.Location, readPair)
}

// findSecret returns the last value for a name. Each line must be correct, so
// that a mistake in the file is not the same as an absent secret.
func findSecret(path, wanted string, read func([]byte) (name, value []byte, ok bool)) ([]byte, error) {
	data, err := os.ReadFile(path)
	if err != nil {
		return nil, err
	}
	defer clear(data)
	if !utf8.Valid(data) {
		return nil, errors.New("the file is not UTF-8 text")
	}
	var found []byte
	for index, line := range bytes.Split(data, []byte("\n")) {
		line = bytes.TrimSpace(line)
		if len(line) == 0 || line[0] == '#' {
			continue
		}
		name, value, ok := read(line)
		if !ok || len(name) == 0 {
			clear(found)
			return nil, fmt.Errorf("line %d is not a name, = and a value", index+1)
		}
		if string(name) == wanted {
			clear(found)
			// An empty value is not nil, because the file has the name.
			found = append([]byte{}, value...)
		}
	}
	if found == nil {
		return nil, ErrSecretNotFound
	}
	return found, nil
}

func readPair(line []byte) (name, value []byte, ok bool) {
	name, value, ok = bytes.Cut(line, []byte("="))
	return bytes.TrimRightFunc(name, unicode.IsSpace), bytes.TrimSpace(value), ok
}

func readDotEnvLine(line []byte) (name, value []byte, ok bool) {
	name, text, ok := readPair(bytes.TrimPrefix(line, []byte("export ")))
	var rest []byte
	switch {
	case !ok:
		return nil, nil, false
	case bytes.HasPrefix(text, []byte("'")):
		value, rest, ok = bytes.Cut(text[1:], []byte("'"))
	case bytes.HasPrefix(text, []byte(`"`)):
		value, rest, ok = unquote(text[1:])
	default:
		return name, withoutComment(text), true
	}
	rest = bytes.TrimSpace(rest)
	return name, value, ok && (len(rest) == 0 || rest[0] == '#')
}

func withoutComment(text []byte) []byte {
	for index, character := range text {
		if character != '#' {
			continue
		}
		if value := bytes.TrimSpace(text[:index]); index == 0 || len(value) < index {
			return value
		}
	}
	return text
}

// unquote decodes the text after the first " and returns the text after the last
// one. It decodes in the same memory, which findSecret then clears.
func unquote(text []byte) (value, rest []byte, ok bool) {
	value = text[:0]
	for index := 0; index < len(text); index++ {
		character := text[index]
		if character == '"' {
			return value, text[index+1:], true
		}
		if character == '\\' && index+1 < len(text) {
			index++
			switch character = text[index]; character {
			case 'n':
				character = '\n'
			case 'r':
				character = '\r'
			case 't':
				character = '\t'
			case '"', '\\', '$':
			default:
				value = append(value, '\\')
			}
		}
		value = append(value, character)
	}
	return nil, nil, false
}

// ArgumentSecretResolver gets secrets from the arguments of the program. Make it
// with NewArgumentSecretResolver.
//
// Other users of the computer can see the arguments of a program, and a shell
// can keep them in its history. Use this for a test, and a file or a store for
// other work.
type ArgumentSecretResolver struct {
	// A function, because fmt shows the contents of a map.
	find func(name string) (value string, found bool)
}

// NewArgumentSecretResolver reads arguments, which are usually os.Args[1:].
//
// The argument is --secret NAME=VALUE or --secret=NAME=VALUE. The name is the
// exact text of the token. The last argument with a name wins, and -- ends the
// arguments that this reads.
func NewArgumentSecretResolver(arguments []string) (ArgumentSecretResolver, error) {
	secrets := map[string]string{}
	for index := 0; index < len(arguments) && arguments[index] != "--"; index++ {
		pair, joined := strings.CutPrefix(arguments[index], "--secret=")
		if !joined {
			if arguments[index] != "--secret" {
				continue
			}
			pair = ""
			if index++; index < len(arguments) {
				pair = arguments[index]
			}
		}
		name, value, found := strings.Cut(pair, "=")
		if name == "" || !found {
			return ArgumentSecretResolver{}, errors.New("an argument after --secret must have the form NAME=VALUE")
		}
		secrets[name] = value
	}
	return ArgumentSecretResolver{func(name string) (string, bool) {
		value, found := secrets[name]
		return value, found
	}}, nil
}

// Resolve returns the value from the arguments.
func (resolver ArgumentSecretResolver) Resolve(_ context.Context, lookup SecretLookup) ([]byte, error) {
	if err := withoutVersion(lookup); err != nil {
		return nil, err
	}
	if resolver.find == nil {
		return nil, ErrSecretNotFound
	}
	value, found := resolver.find(lookup.Location)
	if !found {
		return nil, ErrSecretNotFound
	}
	return []byte(value), nil
}

// ChainSecretResolver asks other resolvers in order, and returns the first value.
//
// It asks the next resolver only if one does not have the secret. Another error
// stops the search, because the next resolver can have an old value.
type ChainSecretResolver []SecretResolver

// Resolve returns the first value.
func (chain ChainSecretResolver) Resolve(ctx context.Context, lookup SecretLookup) ([]byte, error) {
	for _, resolver := range chain {
		value, err := resolver.Resolve(ctx, lookup)
		if !errors.Is(err, ErrSecretNotFound) {
			return value, err
		}
	}
	return nil, ErrSecretNotFound
}
