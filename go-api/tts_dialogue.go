package readerapi

import (
	"regexp"
	"strings"
	"unicode"
)

const dialogueTTSMode = "dialogue-v1"

const (
	dialogueTitle = `(?i:anh|ông|chàng|cậu|hắn|cô|bà|nàng|chị|ả)`
	dialogueName  = `\p{Lu}[\p{L}\p{M}]*(?:[ \t]+\p{Lu}[\p{L}\p{M}]*){0,3}`
	dialogueVerb  = `(?i:nói|hỏi|đáp|trả lời|thì thầm|lẩm bẩm|quát|kêu lên|hét lên|lên tiếng|tiếp lời|bảo)`
	dialogueWho   = `(` + dialogueTitle + `(?:[ \t]+` + dialogueName + `)?|` + dialogueName + `)`
)

var (
	quotedDialogue = regexp.MustCompile(`“[^”\r\n]+”|"[^"\r\n]+"|«[^»\r\n]+»`)
	dashedDialogue = regexp.MustCompile(`(?m)^[ \t]*[—–-][ \t]+[^\r\n]+`)
	dialogueAside  = regexp.MustCompile(`[ \t]+[—–-][ \t]+`)
	dialogueBefore = regexp.MustCompile(dialogueWho + `[ \t]+` + dialogueVerb + `[ \t]*:[ \t]*$`)
	dialogueAfter  = regexp.MustCompile(`^[ \t]*,?[ \t]*` + dialogueWho + `[ \t]+` + dialogueVerb + `(?:$|[^\p{L}\p{M}])`)
	dialogueTitles = regexp.MustCompile(`(?:^|[^\p{L}\p{M}])(` + dialogueTitle + `)[ \t]+(` + dialogueName + `)`)
)

func titleRole(word string) string {
	switch strings.ToLower(word) {
	case "anh", "ông", "chàng", "cậu", "hắn":
		return "male"
	case "cô", "bà", "nàng", "chị", "ả":
		return "female"
	}
	return ""
}

type dialogueSpan struct {
	start, end int
	speaker    string
}

func dialogueSpeaker(pattern *regexp.Regexp, text string) string {
	if match := pattern.FindStringSubmatch(text); match != nil {
		return match[1]
	}
	return ""
}

// Evidence comes from attribution and narrative titles, never from a character's name alone.
func dialogueChunks(text string) []ttsChunk {
	quotes := quotedDialogue.FindAllStringIndex(text, -1)
	dashes := dashedDialogue.FindAllStringIndex(text, -1)
	var spans []dialogueSpan
	var narration strings.Builder
	for len(quotes) > 0 || len(dashes) > 0 {
		var span dialogueSpan
		if len(dashes) > 0 && (len(quotes) == 0 || dashes[0][0] < quotes[0][0]) {
			start, end := dashes[0][0], dashes[0][1]
			dashes = dashes[1:]
			for len(quotes) > 0 && quotes[0][0] < end {
				quotes = quotes[1:]
			}
			line := strings.TrimLeftFunc(text[start:end], unicode.IsSpace)
			spoken := strings.TrimLeftFunc(strings.TrimLeft(line, "-–—"), unicode.IsSpace)
			span = dialogueSpan{start: end - len(spoken), end: end}
			if aside := dialogueAside.FindStringIndex(spoken); aside != nil {
				if speaker := dialogueSpeaker(dialogueAfter, spoken[aside[1]:]); speaker != "" {
					span.end = span.start + aside[0]
					span.speaker = speaker
				}
			}
			if span.speaker == "" {
				before := strings.TrimRightFunc(text[:start], unicode.IsSpace)
				span.speaker = dialogueSpeaker(dialogueBefore, before[strings.LastIndexByte(before, '\n')+1:])
			}
		} else {
			start, end := quotes[0][0], quotes[0][1]
			quotes = quotes[1:]
			head := text[strings.LastIndexByte(text[:start], '\n')+1 : start]
			tail, _, _ := strings.Cut(text[end:], "\n")
			speaker := dialogueSpeaker(dialogueAfter, tail)
			if previous := dialogueSpeaker(dialogueBefore, head); previous != "" {
				if speaker != "" && !strings.EqualFold(speaker, previous) {
					speaker = ""
				} else {
					speaker = previous
				}
			}
			span = dialogueSpan{start, end, speaker}
		}
		spans = append(spans, span)
	}
	if len(spans) == 0 {
		return chunkText(text)
	}

	end := 0
	for _, span := range spans {
		narration.WriteString(text[end:span.start])
		narration.WriteByte('\n')
		end = span.end
	}
	narration.WriteString(text[end:])
	roles := make(map[string]string)
	for _, match := range dialogueTitles.FindAllStringSubmatch(narration.String(), -1) {
		name, role := strings.ToLower(strings.Join(strings.Fields(match[2]), " ")), titleRole(match[1])
		if previous, found := roles[name]; found && previous != role {
			roles[name] = ""
		} else {
			roles[name] = role
		}
	}
	chunks := []ttsChunk{}
	offset := 0
	appendChunks := func(part, role, speaker string) {
		for _, chunk := range chunkText(part) {
			chunk.ChunkIndex = len(chunks)
			chunk.StartCharacter += offset
			chunk.EndCharacter += offset
			chunk.Role = role
			chunk.Speaker = speaker
			chunks = append(chunks, chunk)
		}
		offset += utf16Length([]rune(part))
	}
	end = 0
	for _, span := range spans {
		words := strings.Fields(span.speaker)
		if len(words) == 0 {
			continue
		}
		role := titleRole(words[0])
		name := words
		if role != "" {
			name = words[1:]
		}
		speaker := strings.Join(name, " ")
		if role == "" {
			role = roles[strings.ToLower(speaker)]
		}
		if role != "" || speaker != "" {
			appendChunks(text[end:span.start], "", "")
			appendChunks(text[span.start:span.end], role, speaker)
			end = span.end
		}
	}
	appendChunks(text[end:], "", "")
	return chunks
}
