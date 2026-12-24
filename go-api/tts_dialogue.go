package readerapi

import (
	"regexp"
	"slices"
	"strings"
	"unicode"
	"unicode/utf8"
)

const dialogueTTSMode = "dialogue-v1"

var (
	quoteMarks    = regexp.MustCompile(`["“”«»]`)
	dashLines     = regexp.MustCompile(`(?m)^[ \t]*[—–―－-](?:[ \t]+[^\r\n]+|[\p{L}“"][^\r\n]*)`)
	dialogueAside = regexp.MustCompile(`[ \t]+[—–―－-][ \t]+`)
)

type dialogueSpan struct {
	start, end int
	dashed     bool
}

func quoteStart(r rune) bool { return r == '“' || r == '"' || r == '«' }

func closingQuote(open, close rune) bool {
	return open == '“' && close == '”' || open == '"' && close == '"' || open == '«' && close == '»'
}

func atLineStart(text string, pos int) bool {
	line := text[strings.LastIndexByte(text[:pos], '\n')+1 : pos]
	return strings.TrimSpace(line) == ""
}

// Some EPUBs use a second opening curly quote as the closing mark.
func reversedCurlyCloser(text string, start, end int) bool {
	before := text[:start]
	trimmed := strings.TrimRightFunc(before, unicode.IsSpace)
	last, _ := utf8.DecodeLastRuneInString(trimmed)
	if !strings.ContainsRune(".!?…", last) {
		return false
	}
	after := text[end:]
	next, _ := utf8.DecodeRuneInString(after)
	if strings.ContainsRune(".!?…", next) {
		return true
	}
	if len(before) != len(trimmed) && unicode.IsSpace(next) && next != '\n' && next != '\r' {
		return true
	}
	return readAttribution(after, false).identified()
}

func quoteSpans(text string) []dialogueSpan {
	var spans []dialogueSpan
	open := -1
	var opening rune
	for _, mark := range quoteMarks.FindAllStringIndex(text, -1) {
		pos, end := mark[0], mark[1]
		current, _ := utf8.DecodeRuneInString(text[pos:end])
		if open >= 0 {
			body := text[open+utf8.RuneLen(opening) : pos]
			validLength := len(body) <= 8192 && strings.Count(body, "\n\n") <= 3
			if validLength {
				close := closingQuote(opening, current)
				if current == '"' && close && atLineStart(text, pos) {
					// A straight quote beginning a new paragraph of speech is usually an opener.
					rest, _, _ := strings.Cut(text[end:], "\n")
					close = strings.TrimSpace(rest) == "" || strings.HasPrefix(rest, " ") && readAttribution(rest, false).identified()
				}
				if close || opening == '“' && current == '“' && !atLineStart(text, pos) && reversedCurlyCloser(text, pos, end) {
					if strings.TrimSpace(body) != "" {
						spans = append(spans, dialogueSpan{start: open, end: end})
					}
					open = -1
					continue
				}
				// Preserve a nested quote of a different style inside the spoken text.
				if current != opening && !atLineStart(text, pos) {
					continue
				}
			}
			open = -1
		}
		if quoteStart(current) {
			open, opening = pos, current
		}
	}
	return spans
}

func dialogueSpans(text string) []dialogueSpan {
	quotes := quoteSpans(text)
	spans := slices.Clone(quotes)
	i := 0
	for _, dash := range dashLines.FindAllStringIndex(text, -1) {
		for i < len(quotes) && quotes[i].end <= dash[0] {
			i++
		}
		if i < len(quotes) && quotes[i].start < dash[1] {
			continue
		}
		spoken := strings.TrimLeftFunc(strings.TrimLeft(strings.TrimSpace(text[dash[0]:dash[1]]), "-–—―－"), unicode.IsSpace)
		if spoken != "" {
			start := dash[0] + strings.Index(text[dash[0]:dash[1]], spoken)
			spans = append(spans, dialogueSpan{start: start, end: dash[1], dashed: true})
		}
	}
	slices.SortFunc(spans, func(a, b dialogueSpan) int { return a.start - b.start })
	return spans
}

type spokenSpan struct {
	dialogueSpan
	speaker dialogueSpeaker
}

func attributedDialogue(text string, spans []dialogueSpan) ([]spokenSpan, string) {
	var spoken []spokenSpan
	var narration strings.Builder
	start := 0
	for i, span := range spans {
		next := len(text)
		if i+1 < len(spans) {
			next = spans[i+1].start
		}
		before := readAttribution(text[start:span.start], true)
		after := readAttribution(text[span.end:next], false)
		if span.dashed {
			for _, aside := range dialogueAside.FindAllStringIndex(text[span.start:span.end], -1) {
				tag := readAttribution(text[span.start+aside[1]:span.end], false)
				if tag.identified() {
					span.end = span.start + aside[0]
					after = tag
					break
				}
			}
		}
		speaker := reconcileAttribution(before, after)
		narration.WriteString(text[start:span.start])
		narration.WriteByte(0)
		if speaker.identified() {
			spoken = append(spoken, spokenSpan{span, speaker})
		}
		start = span.end
	}
	narration.WriteString(text[start:])
	return spoken, narration.String()
}

func dialogueChunks(text string) []ttsChunk {
	spans := dialogueSpans(text)
	if len(spans) == 0 {
		return chunkText(text)
	}
	spoken, narration := attributedDialogue(text, spans)
	roles, names, aliases := dialogueRoles(text, narration, spans, spoken)
	chunks := []ttsChunk{}
	offset := 0
	appendChunks := func(part, role, speaker string) {
		for _, chunk := range chunkText(part) {
			if strings.IndexFunc(chunk.Text, func(r rune) bool {
				return unicode.IsLetter(r) || unicode.IsNumber(r) || unicode.IsSymbol(r)
			}) < 0 {
				continue
			}
			chunk.ChunkIndex = len(chunks)
			chunk.StartCharacter += offset
			chunk.EndCharacter += offset
			chunk.Role = role
			chunk.Speaker = speaker
			chunks = append(chunks, chunk)
		}
		offset += utf16Length([]rune(part))
	}
	end := 0
	for _, span := range spoken {
		role := span.speaker.role
		name := span.speaker.name
		if name != "" && role == "" && names[speakerIdentity(name)] == "" {
			continue
		}
		if canonical := aliases[speakerIdentity(name)]; canonical != "" {
			name = canonical
		}
		if role == "" {
			role = roles[speakerIdentity(name)].role
		}
		appendChunks(text[end:span.start], "", "")
		appendChunks(text[span.start:span.end], role, name)
		end = span.end
	}
	appendChunks(text[end:], "", "")
	return chunks
}
