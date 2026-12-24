package readerapi

import (
	"regexp"
	"strings"
	"unicode"
	"unicode/utf8"
)

const (
	maleTitle     = `sư huynh|sư đệ|đại hán|hán tử|lão giả|nam tử|nam nhân|nam tu|thiếu niên|ông lão|lão ông|anh ta|anh ấy|ông ấy|chàng|hắn|anh|ông|cậu|gã|lão`
	femaleTitle   = `sư tỷ|sư tỉ|sư muội|thiếu nữ|mỹ phụ|phụ nhân|nữ tử|nữ nhân|nữ tu|bà lão|cô ta|cô ấy|chị ấy|bà ấy|nàng|cô|bà|chị|ả`
	personTitle   = `(?i:` + maleTitle + `|` + femaleTitle + `)`
	personName    = `\p{Lu}[\p{L}\p{M}]*(?:[ \t]+\p{Lu}[\p{L}\p{M}]*){0,3}`
	wordEnd       = `(?:$|[^\p{L}\p{M}])`
	nameHonorific = `(?i:sư huynh|sư đệ|sư tỷ|sư tỉ|sư muội|huynh|đệ|tỷ|tỉ|muội)`
)

var (
	namedSubject    = regexp.MustCompile(`^` + personName)
	titledSubject   = regexp.MustCompile(`^(?:(?i:vị|một|hắc y|bạch y|thanh y|hồng y)\s+)*(` + personTitle + `)` + wordEnd)
	titleSuffix     = regexp.MustCompile(`^[ \t]+(` + personTitle + `)` + wordEnd)
	maleRole        = regexp.MustCompile(`^(?i:` + maleTitle + `|huynh|đệ)$`)
	narrativeTitle  = regexp.MustCompile(`(?:^|[^\p{L}\p{M}])(` + personTitle + `)[ \t]+(` + personName + `)`)
	narrativeAlias  = regexp.MustCompile(`(?:^|[^\p{L}\p{M}])(` + personName + `)[ \t]+(` + nameHonorific + `)` + wordEnd)
	speakerIntro    = regexp.MustCompile(`^(?i:lúc này|nghe vậy|nghe xong|trả lời xong|sau đó),[ \t]*`)
	voiceOf         = regexp.MustCompile(`^(?i:giọng nói|tiếng nói)[ \t]+(?:(?i:của)[ \t]+)?`)
	spokenAction    = regexp.MustCompile(`(?i)nói|hỏi|đáp|trả lời|thì thầm|lẩm bẩm|lẩm nhẩm|quát|kêu lên|hét lên|lên tiếng|tiếp lời|bảo|giải thích|nhấn mạnh|thừa nhận|chia sẻ|cắt ngang`)
	reportedSpeech  = regexp.MustCompile(`(?:^|[^\p{L}\p{M}])(?i:nghe|nhớ|lời|tiếng|không|chưa|đừng)[ \t]+[^,]*$`)
	reportedRestart = regexp.MustCompile(`(?i)(?:,|\s(?:rồi|mới|bèn|liền)\s)`)
	sentenceBreak   = regexp.MustCompile(`[.!?…]+[ \t\r\n]+|\r?\n[ \t]*\r?\n`)
	capitalNames    = regexp.MustCompile(personName)
)

type dialogueSpeaker struct {
	name, role string
	direct     bool
}

func (s dialogueSpeaker) identified() bool { return s.name != "" || s.role != "" }

func speakerIdentity(name string) string { return strings.ToLower(name) }

func characterName(name string) bool {
	for _, word := range strings.Fields(strings.ToLower(name)) {
		switch word {
		case "giọng", "lời", "tiếng", "câu", "điều", "nghe", "thấy", "vừa", "chợt", "lúc", "sau", "trước", "như", "thật", "tất", "đây", "đó", "nếu", "còn", "một", "hai", "hắn", "nàng",
			"ba", "bị", "bóng", "bất", "cho", "chỉ", "chờ", "cách", "cái", "cũng", "dù", "gặp", "hay", "hoặc", "không", "khóe", "khuôn", "làm", "lần", "lão", "mà", "mắt", "mặt",
			"mặc", "ngay", "ngoài", "người", "ngực", "ngón", "nghĩ", "nhóm", "nhân", "nhưng", "những", "nó", "nói", "nụ", "quả", "sắc", "suy", "theo", "thở", "tiếp", "trong", "trên",
			"trải", "tuy", "tên", "từ", "tốc", "vài", "vị", "vốn", "vẻ", "ánh", "áng", "đôi", "đồng", "đầu", "đến", "đợi", "đột", "ở":
			return false
		}
	}
	return name != ""
}

func roleFromTitle(title string) string {
	if maleRole.MatchString(title) {
		return "male"
	}
	return "female"
}

func speakerSubject(text string) (dialogueSpeaker, string) {
	if title := titledSubject.FindStringSubmatchIndex(text); title != nil {
		role := roleFromTitle(text[title[2]:title[3]])
		rest := strings.TrimLeftFunc(text[title[3]:], unicode.IsSpace)
		name := namedSubject.FindString(rest)
		if characterName(name) {
			return dialogueSpeaker{name: name, role: role}, rest[len(name):]
		}
		return dialogueSpeaker{role: role}, rest
	}
	name := namedSubject.FindString(text)
	if !characterName(name) {
		return dialogueSpeaker{}, text
	}
	rest := text[len(name):]
	if title := titleSuffix.FindStringSubmatchIndex(rest); title != nil {
		return dialogueSpeaker{name: name, role: roleFromTitle(rest[title[2]:title[3]])}, rest[title[3]:]
	}
	return dialogueSpeaker{name: name}, rest
}

// Take only the nearest narrator clause. A clause ending in a colon introduces
// the next speech, so it cannot be a trailing attribution for the previous one.
func readAttribution(text string, before bool) dialogueSpeaker {
	text = strings.TrimSpace(text)
	if before {
		if !strings.HasSuffix(text, ":") {
			return dialogueSpeaker{}
		}
		text = strings.TrimSpace(strings.TrimSuffix(text, ":"))
		if i := strings.LastIndex(text, "\n\n"); i >= 0 {
			text = strings.TrimSpace(text[i+2:])
		}
		if i := strings.LastIndexAny(text, ".!?…"); i >= 0 {
			text = strings.TrimSpace(text[i+1:])
		}
	} else {
		text = strings.TrimLeft(text, ",.!?… \t")
		text = strings.TrimSpace(text)
		if i := strings.Index(text, "\n\n"); i >= 0 {
			text = text[:i]
		}
		if i := strings.IndexAny(text, ".!?…:"); i >= 0 {
			if text[i] == ':' {
				return dialogueSpeaker{}
			}
			text = text[:i]
		}
	}
	if text == "" || len(text) > 500 {
		return dialogueSpeaker{}
	}
	text = speakerIntro.ReplaceAllString(text, "")
	if intro := voiceOf.FindString(text); intro != "" {
		speaker, _ := speakerSubject(text[len(intro):])
		speaker.direct = true
		return speaker
	}
	speaker, rest := speakerSubject(text)
	if !speaker.identified() {
		return dialogueSpeaker{}
	}
	for _, verb := range spokenAction.FindAllStringIndex(rest, -1) {
		lead := rest[:verb[0]]
		left, _ := utf8.DecodeLastRuneInString(lead)
		right, _ := utf8.DecodeRuneInString(rest[verb[1]:])
		if unicode.IsLetter(left) || unicode.IsMark(left) || unicode.IsLetter(right) || unicode.IsMark(right) {
			continue
		}
		speaker.direct = strings.TrimSpace(lead) == ""
		if breaks := reportedRestart.FindAllStringIndex(lead, -1); len(breaks) > 0 {
			lead = lead[breaks[len(breaks)-1][1]:]
		}
		if !reportedSpeech.MatchString(lead) {
			return speaker
		}
	}
	return dialogueSpeaker{}
}

func reconcileAttribution(before, after dialogueSpeaker) dialogueSpeaker {
	if !before.identified() {
		return after
	}
	if !after.identified() {
		return before
	}
	if before.name != "" && after.name != "" && !strings.EqualFold(before.name, after.name) ||
		before.role != "" && after.role != "" && before.role != after.role {
		return dialogueSpeaker{}
	}
	if before.name == "" {
		before.name = after.name
	}
	if before.role == "" {
		before.role = after.role
	}
	before.direct = before.direct || after.direct
	return before
}

type roleEvidence struct {
	role  string
	level int
	count int
}

func narratorNames(narration string) map[string]string {
	names := make(map[string]string)
	mentions := make(map[string]int)
	for _, pos := range capitalNames.FindAllStringIndex(narration, -1) {
		preceding := strings.TrimRight(narration[:pos[0]], " \t\r")
		last, _ := utf8.DecodeLastRuneInString(preceding)
		sentenceStart := last == utf8.RuneError || strings.ContainsRune("\x00\n.!?…:", last)
		words := strings.Fields(narration[pos[0]:pos[1]])
		for start := range words {
			for end := start + 1; end <= len(words); end++ {
				if name := strings.Join(words[start:end], " "); characterName(name) {
					key := speakerIdentity(name)
					mentions[key]++
					if !sentenceStart || end-start > 1 && mentions[key] >= 2 {
						names[key] = name
					}
				}
			}
		}
	}
	return names
}

func dialogueRoles(text, narration string, spans []dialogueSpan, spoken []spokenSpan) (map[string]roleEvidence, map[string]string, map[string]string) {
	roles := make(map[string]roleEvidence)
	names := narratorNames(narration)
	aliases := make(map[string]string)
	add := func(name, role string, level int) {
		if !characterName(name) {
			return
		}
		key := speakerIdentity(name)
		current := roles[key]
		switch {
		case current.level < level:
			roles[key] = roleEvidence{role, level, 1}
		case current.level == level && current.role == role:
			current.count++
			roles[key] = current
		case current.level == level && current.role != role:
			roles[key] = roleEvidence{level: level}
		}
	}
	for _, match := range narrativeTitle.FindAllStringSubmatch(narration, -1) {
		add(match[2], roleFromTitle(match[1]), 2)
	}
	for _, span := range spoken {
		name := span.speaker.name
		if name != "" && (span.speaker.direct || span.speaker.role != "") {
			names[speakerIdentity(name)] = name
		}
	}
	for name := range roles {
		if _, ok := names[name]; !ok {
			names[name] = name
		}
	}
	// A short, titled reference can resolve to a longer name when that first
	// word has exactly one full-name candidate in the chapter.
	fullNames := make(map[string]string)
	for candidate, display := range names {
		if first, _, found := strings.Cut(candidate, " "); found {
			if previous, seen := fullNames[first]; seen && previous != display {
				fullNames[first] = ""
			} else {
				fullNames[first] = display
			}
		}
	}
	resolveTitle := func(name, role string) {
		key := speakerIdentity(name)
		if full := fullNames[key]; full != "" {
			aliases[key] = full
			name = full
		}
		add(name, role, 2)
	}
	for _, span := range spoken {
		if span.speaker.name != "" && span.speaker.role != "" {
			resolveTitle(span.speaker.name, span.speaker.role)
		}
	}
	for _, match := range narrativeAlias.FindAllStringSubmatch(narration, -1) {
		resolveTitle(match[1], roleFromTitle(match[2]))
	}

	// A spoken address such as “Hàn huynh” describes its named addressee,
	// not the speaker. Use it only for a character already known in this chapter.
	for _, span := range spans {
		quote := text[span.start:span.end]
		for _, match := range narrativeAlias.FindAllStringSubmatch(quote, -1) {
			key := speakerIdentity(match[1])
			if names[key] != "" || fullNames[key] != "" {
				resolveTitle(match[1], roleFromTitle(match[2]))
			}
		}
		for _, match := range narrativeTitle.FindAllStringSubmatch(quote, -1) {
			if names[speakerIdentity(match[2])] != "" {
				resolveTitle(match[2], roleFromTitle(match[1]))
			}
		}
	}

	// A repeated subject-to-pronoun pattern is useful when a novel rarely uses
	// named titles. A competing proper name in the same sentence breaks the link.
	for _, passage := range strings.Split(narration, "\x00") {
		sentences := sentenceBreak.Split(passage, -1)
		for i := 1; i < len(sentences); i++ {
			previous := strings.TrimSpace(sentences[i-1])
			next := strings.TrimSpace(sentences[i])
			if len(previous) > 500 {
				continue
			}
			subject, rest := speakerSubject(previous)
			words := strings.Fields(rest)
			if names[speakerIdentity(subject.name)] == "" || capitalNames.MatchString(rest) ||
				(len(words) < 2 && !spokenAction.MatchString(rest)) {
				continue
			}
			if pronoun := titledSubject.FindStringSubmatchIndex(next); pronoun != nil && pronoun[2] == 0 {
				cue := strings.ToLower(next[pronoun[2]:pronoun[3]])
				switch cue {
				case "hắn", "nàng", "anh ta", "anh ấy", "cô ta", "cô ấy", "chị ấy", "ông ấy", "bà ấy", "cậu":
					add(subject.name, roleFromTitle(cue), 1)
				}
			}
		}
	}
	for name, evidence := range roles {
		if evidence.level == 1 && evidence.count < 2 {
			delete(roles, name)
		}
	}
	return roles, names, aliases
}
