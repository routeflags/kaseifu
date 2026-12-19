/-
The policy glob matcher, modeled and proved.

`src/repo_policy/glob.rs` decides whether a path matches a `.kaseifu.toml`
rule's `match_glob`, and which `{name}` captures it yields. This file writes
down the matching rules from that module's documentation and proves that the
model's match result agrees with a token-by-token split of the whole path:

  * every match the model returns has such a split
    (`matches?_tokensMatch`);
  * every path that has such a split is matched by the model
    (`matches?_isSome_iff`);
  * a match yields one value per declared capture (`matches?_captures_length`)
    and every captured value is non-empty and contains no `/`
    (`matches?_captures_ok`, `CapturesOK`).

The proofs are about the model below. What ties it to the Rust implementation
is `glob-vectors.csv`: `lean --run Glob.lean` checks the model against every
line of it (matches and compile rejections), and
`tests/proof_glob_vectors_test.rs` checks the Rust implementation against the
same file. Changing either side alone makes one of the two checks fail.

The step budget (`MAX_MATCH_STEPS = 200_000`) is not modeled: ordinary
matches finish well below it; the budget stays in the Rust implementation.

Run from this directory:

    lean Glob.lean          # check the definitions and proofs
    lean --run Glob.lean    # also check the shared vectors
-/

namespace Kaseifu

inductive Token where
  | lit (c : Char)
  | one
  | segment
  | deep
  | deepDirs
  | capture (slot : Nat)
  deriving Repr, DecidableEq

structure Pattern where
  tokens : List Token
  names : List String
  deriving Repr

def hasSlash (s : List Char) : Bool :=
  s.any (fun c => c == '/')

def noSlash (s : List Char) : Bool :=
  !hasSlash s

def endsAtBoundary : List Char → Bool
  | [] => true
  | c :: [] => c == '/'
  | _ :: rest => endsAtBoundary rest

def Token.allowsBool (t : Token) (seg : List Char) : Bool :=
  match t with
  | .lit c => seg == [c]
  | .one => match seg with | [c] => c != '/' | _ => false
  | .segment => noSlash seg
  | .deep => true
  | .deepDirs => endsAtBoundary seg
  | .capture _ => !seg.isEmpty && noSlash seg

def Token.Allows (t : Token) (seg : List Char) : Prop :=
  Token.allowsBool t seg = true

inductive TokensMatch : List Token → List Char → Prop
  | nil : TokensMatch [] []
  | cons {t ts seg rest} :
      t.Allows seg → TokensMatch ts rest → TokensMatch (t :: ts) (seg ++ rest)

def lengthsDownTo : Nat → List Nat
  | 0 => [0]
  | n + 1 => (n + 1) :: lengthsDownTo n

def lengthsAtLeast (lo hi : Nat) : List Nat :=
  (lengthsDownTo hi).filter (fun k => decide (lo ≤ k))

theorem mem_lengthsDownTo {n k : Nat} : k ∈ lengthsDownTo n ↔ k ≤ n := by
  induction n with
  | zero =>
    simp [lengthsDownTo]
  | succ n ih =>
    simp only [lengthsDownTo, List.mem_cons, ih]
    omega

theorem mem_lengthsAtLeast {lo hi k : Nat} :
    k ∈ lengthsAtLeast lo hi ↔ lo ≤ k ∧ k ≤ hi := by
  simp [lengthsAtLeast, List.mem_filter, mem_lengthsDownTo, decide_eq_true_eq,
    and_comm]

def firstSome {α β : Type} : List α → (α → Option β) → Option β
  | [], _ => none
  | a :: as, f =>
    match f a with
    | some b => some b
    | none => firstSome as f

theorem firstSome_some {α β : Type} : ∀ (xs : List α) (f : α → Option β) (out : β),
    firstSome xs f = some out → ∃ a ∈ xs, f a = some out := by
  intro xs
  induction xs with
  | nil =>
    intro f out h
    simp [firstSome] at h
  | cons x rest ih =>
    intro f out h
    cases hx : f x with
    | some d =>
      simp [firstSome, hx] at h
      subst h
      exact ⟨x, by simp, hx⟩
    | none =>
      simp [firstSome, hx] at h
      obtain ⟨a, ha, hfa⟩ := ih f out h
      exact ⟨a, by simp [ha], hfa⟩

theorem firstSome_isSome_of_mem {α β : Type} {xs : List α} {f : α → Option β}
    {a : α} {b : β} (ha : a ∈ xs) (hf : f a = some b) :
    ∃ c, firstSome xs f = some c := by
  induction xs with
  | nil => cases ha
  | cons x rest ih =>
    rcases List.mem_cons.mp ha with rfl | hmem
    · exact ⟨b, by simp [firstSome, hf]⟩
    · cases hx : f x with
      | some d =>
        exact ⟨d, by simp [firstSome, hx]⟩
      | none =>
        obtain ⟨c, hc⟩ := ih hmem
        exact ⟨c, by simp [firstSome, hx, hc]⟩

def matchAux : List Token → List Char → List (Option (List Char)) →
    Option (List (Option (List Char)))
  | [], [], vals => some vals
  | [], _ :: _, _ => none
  | t :: ts, path, vals =>
    match t with
    | .lit c =>
      match path with
      | c' :: rest => if c = c' then matchAux ts rest vals else none
      | [] => none
    | .one =>
      match path with
      | c :: rest => if c ≠ '/' then matchAux ts rest vals else none
      | [] => none
    | .segment =>
      firstSome (lengthsDownTo path.length) (fun k =>
        if noSlash (path.take k) then matchAux ts (path.drop k) vals else none)
    | .deep =>
      firstSome (lengthsDownTo path.length) (fun k =>
        matchAux ts (path.drop k) vals)
    | .deepDirs =>
      firstSome (lengthsDownTo path.length) (fun k =>
        if endsAtBoundary (path.take k) then matchAux ts (path.drop k) vals else none)
    | .capture slot =>
      firstSome (lengthsAtLeast 1 path.length) (fun k =>
        let seg := path.take k
        if noSlash seg then
          matchAux ts (path.drop k) (vals.set slot (some seg))
        else none)

def Pattern.matches? (p : Pattern) (path : List Char) :
    Option (List (Option (List Char))) :=
  matchAux p.tokens path (List.replicate p.names.length none)

def CapturesOK (vals : List (Option (List Char))) : Prop :=
  ∀ (i : Nat) (seg : List Char), vals[i]? = some (some seg) →
    seg ≠ [] ∧ noSlash seg = true

theorem capturesOK_set {vals : List (Option (List Char))} {i : Nat} {seg : List Char}
    (hOK : CapturesOK vals) (hne : seg ≠ []) (hslash : noSlash seg = true) :
    CapturesOK (vals.set i (some seg)) := by
  intro j out hout
  rw [List.getElem?_set] at hout
  by_cases hij : i = j
  · subst hij
    by_cases hlen : i < vals.length
    · simp only [↓reduceIte, hlen] at hout
      injection hout with hout1
      injection hout1 with hout2
      subst hout2
      exact ⟨hne, hslash⟩
    · simp only [↓reduceIte, hlen] at hout
      simp at hout
  · simp only [hij, ↓reduceIte] at hout
    exact hOK j out hout

theorem matchAux_sound :
    ∀ (toks : List Token) (path : List Char)
      (vals out : List (Option (List Char))),
      matchAux toks path vals = some out →
      TokensMatch toks path ∧ out.length = vals.length ∧
        (CapturesOK vals → CapturesOK out) := by
  intro toks
  induction toks with
  | nil =>
    intro path vals out h
    cases path with
    | nil =>
      simp only [matchAux, Option.some.injEq] at h
      subst h
      exact ⟨TokensMatch.nil, by simp, fun hOK => hOK⟩
    | cons c rest =>
      simp [matchAux] at h
  | cons t ts ih =>
    intro path vals out h
    cases t with
    | lit c =>
      cases path with
      | nil => simp [matchAux] at h
      | cons c' rest =>
        simp only [matchAux] at h
        split at h
        · rename_i hc
          obtain ⟨htm, hlen, hcaps⟩ := ih rest vals out h
          subst hc
          refine ⟨?_, hlen, hcaps⟩
          simpa using (TokensMatch.cons (t := Token.lit c) (ts := ts)
            (seg := [c]) (rest := rest) (by simp [Token.Allows, Token.allowsBool]) htm)
        · simp at h
    | one =>
      cases path with
      | nil => simp [matchAux] at h
      | cons c rest =>
        simp only [matchAux] at h
        split at h
        · rename_i hc
          obtain ⟨htm, hlen, hcaps⟩ := ih rest vals out h
          refine ⟨?_, hlen, hcaps⟩
          simpa using (TokensMatch.cons (t := Token.one) (ts := ts)
            (seg := [c]) (rest := rest)
            (by simp [Token.Allows, Token.allowsBool, hc]) htm)
        · simp at h
    | segment =>
      simp only [matchAux] at h
      obtain ⟨k, hk, hres⟩ := firstSome_some _ _ out h
      have hk_le : k ≤ path.length := mem_lengthsDownTo.mp hk
      split at hres
      · rename_i hns
        obtain ⟨htm, hlen, hcaps⟩ := ih (path.drop k) vals out hres
        refine ⟨?_, hlen, hcaps⟩
        have hsplit := List.take_append_drop k path
        have hallows : (Token.segment).Allows (path.take k) := by
          simp [Token.Allows, Token.allowsBool, hns]
        rw [← hsplit]
        exact TokensMatch.cons hallows htm
      · simp at hres
    | deep =>
      simp only [matchAux] at h
      obtain ⟨k, hk, hres⟩ := firstSome_some _ _ out h
      obtain ⟨htm, hlen, hcaps⟩ := ih (path.drop k) vals out hres
      refine ⟨?_, hlen, hcaps⟩
      have hsplit := List.take_append_drop k path
      have hallows : (Token.deep).Allows (path.take k) := by
        simp [Token.Allows, Token.allowsBool]
      rw [← hsplit]
      exact TokensMatch.cons hallows htm
    | deepDirs =>
      simp only [matchAux] at h
      obtain ⟨k, hk, hres⟩ := firstSome_some _ _ out h
      split at hres
      · rename_i hb
        obtain ⟨htm, hlen, hcaps⟩ := ih (path.drop k) vals out hres
        refine ⟨?_, hlen, hcaps⟩
        have hsplit := List.take_append_drop k path
        have hallows : (Token.deepDirs).Allows (path.take k) := by
          simp [Token.Allows, Token.allowsBool, hb]
        rw [← hsplit]
        exact TokensMatch.cons hallows htm
      · simp at hres
    | capture slot =>
      simp only [matchAux] at h
      obtain ⟨k, hk, hres⟩ := firstSome_some _ _ out h
      have hkge : 1 ≤ k := (mem_lengthsAtLeast.mp hk).1
      have hkle : k ≤ path.length := (mem_lengthsAtLeast.mp hk).2
      split at hres
      · rename_i hns
        obtain ⟨htm, hlen, hcaps⟩ := ih (path.drop k) (vals.set slot (some (path.take k))) out hres
        have hne : path.take k ≠ [] := by
          intro hnil
          have hlen_take : (path.take k).length = 0 := by simp [hnil]
          rw [List.length_take] at hlen_take
          omega
        refine ⟨?_, ?_, ?_⟩
        · have hsplit := List.take_append_drop k path
          have hallows : (Token.capture slot).Allows (path.take k) := by
            simp [Token.Allows, Token.allowsBool, hns, hne]
          rw [← hsplit]
          exact TokensMatch.cons hallows htm
        · rw [hlen, List.length_set]
        · intro hOK
          exact hcaps (capturesOK_set (vals := vals) (i := slot)
            (seg := path.take k) hOK hne hns)
      · simp at hres

end Kaseifu

namespace Kaseifu

theorem matchAux_complete :
    ∀ (toks : List Token) (path : List Char) (vals : List (Option (List Char))),
      TokensMatch toks path → ∃ out, matchAux toks path vals = some out := by
  intro toks
  induction toks with
  | nil =>
    intro path vals hm
    cases hm with
    | nil => exact ⟨vals, by simp [matchAux]⟩
  | cons t ts ih =>
    intro path vals hm
    cases hm with
    | @cons _ _ seg rest hAllows hRest =>
      cases t with
      | lit c =>
        simp only [Token.Allows, Token.allowsBool] at hAllows
        have hseg : seg = [c] := by simpa using hAllows
        subst hseg
        obtain ⟨out, hout⟩ := ih rest vals hRest
        refine ⟨out, ?_⟩
        simpa [matchAux] using hout
      | one =>
        cases seg with
        | nil => simp [Token.Allows, Token.allowsBool] at hAllows
        | cons c crest =>
          cases crest with
          | cons d restseg =>
            simp [Token.Allows, Token.allowsBool] at hAllows
          | nil =>
            simp only [Token.Allows, Token.allowsBool] at hAllows
            have hc : c ≠ '/' := by simpa using hAllows
            obtain ⟨out, hout⟩ := ih rest vals hRest
            refine ⟨out, ?_⟩
            simpa [matchAux, hc] using hout
      | segment =>
        simp only [Token.Allows, Token.allowsBool] at hAllows
        have hk : seg.length ∈ lengthsDownTo (seg ++ rest).length := by
          apply mem_lengthsDownTo.mpr
          rw [List.length_append]
          omega
        obtain ⟨out, hout⟩ := ih rest vals hRest
        let f : Nat → Option (List (Option (List Char))) := fun k =>
          if noSlash (List.take k (seg ++ rest)) = true then
            matchAux ts (List.drop k (seg ++ rest)) vals
          else none
        have hf : f seg.length = some out := by
          simp [f, hAllows, hout]
        obtain ⟨res, hres⟩ := firstSome_isSome_of_mem (f := f) hk hf
        refine ⟨res, ?_⟩
        simpa [matchAux, f] using hres
      | deep =>
        have hk : seg.length ∈ lengthsDownTo (seg ++ rest).length := by
          apply mem_lengthsDownTo.mpr
          rw [List.length_append]
          omega
        obtain ⟨out, hout⟩ := ih rest vals hRest
        let f : Nat → Option (List (Option (List Char))) := fun k =>
          matchAux ts (List.drop k (seg ++ rest)) vals
        have hf : f seg.length = some out := by
          simp [f, hout]
        obtain ⟨res, hres⟩ := firstSome_isSome_of_mem (f := f) hk hf
        refine ⟨res, ?_⟩
        simpa [matchAux, f] using hres
      | deepDirs =>
        simp only [Token.Allows, Token.allowsBool] at hAllows
        have hk : seg.length ∈ lengthsDownTo (seg ++ rest).length := by
          apply mem_lengthsDownTo.mpr
          rw [List.length_append]
          omega
        obtain ⟨out, hout⟩ := ih rest vals hRest
        let f : Nat → Option (List (Option (List Char))) := fun k =>
          if endsAtBoundary (List.take k (seg ++ rest)) = true then
            matchAux ts (List.drop k (seg ++ rest)) vals
          else none
        have hf : f seg.length = some out := by
          simp [f, hAllows, hout]
        obtain ⟨res, hres⟩ := firstSome_isSome_of_mem (f := f) hk hf
        refine ⟨res, ?_⟩
        simpa [matchAux, f] using hres
      | capture slot =>
        simp only [Token.Allows, Token.allowsBool, Bool.and_eq_true_iff] at hAllows
        have hne : seg ≠ [] := by
          intro hnil
          have hempty : seg.isEmpty = true := by simp [hnil]
          rw [hempty] at hAllows
          simp at hAllows
        have hpos : 0 < seg.length := List.length_pos_iff.mpr hne
        have hns : noSlash seg = true := hAllows.2
        have hk : seg.length ∈ lengthsAtLeast 1 (seg ++ rest).length := by
          apply mem_lengthsAtLeast.mpr
          constructor
          · omega
          · rw [List.length_append]; omega
        obtain ⟨out, hout⟩ := ih rest (vals.set slot (some seg)) hRest
        let f : Nat → Option (List (Option (List Char))) := fun k =>
          let seg' := List.take k (seg ++ rest)
          if noSlash seg' = true then
            matchAux ts (List.drop k (seg ++ rest)) (vals.set slot (some seg'))
          else none
        have hf : f seg.length = some out := by
          simp [f, hns, hout]
        obtain ⟨res, hres⟩ := firstSome_isSome_of_mem (f := f) hk hf
        refine ⟨res, ?_⟩
        simpa [matchAux, f] using hres

end Kaseifu

namespace Kaseifu

def isAsciiLower (c : Char) : Bool := decide ('a' ≤ c ∧ c ≤ 'z')
def isAsciiUpper (c : Char) : Bool := decide ('A' ≤ c ∧ c ≤ 'Z')
def isAsciiDigit (c : Char) : Bool := decide ('0' ≤ c ∧ c ≤ '9')

def validCaptureName (name : List Char) : Bool :=
  match name with
  | [] => false
  | first :: rest =>
    (isAsciiLower first || isAsciiUpper first || first == '_') &&
    rest.all (fun c => isAsciiLower c || isAsciiUpper c || isAsciiDigit c || c == '_' || c == '-') &&
    decide (name.length ≤ 32)

inductive Mode where
  | normal
  | capture (acc : List Char)
  deriving Repr

def compileGo : List Char → List Token → List String → Mode → Option Pattern
  | [], toks, names, .normal => some { tokens := toks, names := names }
  | [], _, _, .capture _ => none
  | c :: rest, toks, names, .capture acc =>
      if c = '}' then
        let nameChars := acc.reverse
        let name := String.ofList nameChars
        if validCaptureName nameChars && !names.contains name then
          compileGo rest (toks ++ [.capture names.length]) (names ++ [name]) .normal
        else none
      else
        compileGo rest toks names (.capture (c :: acc))
  | '?' :: rest, toks, names, .normal =>
      compileGo rest (toks ++ [.one]) names .normal
  | '*' :: '*' :: '/' :: rest, toks, names, .normal =>
      compileGo rest (toks ++ [.deepDirs]) names .normal
  | '*' :: '*' :: rest, toks, names, .normal =>
      compileGo rest (toks ++ [.deep]) names .normal
  | '*' :: rest, toks, names, .normal =>
      compileGo rest (toks ++ [.segment]) names .normal
  | '{' :: rest, toks, names, .normal =>
      compileGo rest toks names (.capture [])
  | '}' :: _, _, _, .normal => none
  | c :: rest, toks, names, .normal =>
      compileGo rest (toks ++ [.lit c]) names .normal

def compilePattern (s : List Char) : Option Pattern :=
  match s with
  | [] => none
  | '/' :: _ => none
  | _ => compileGo s [] [] .normal

def joinWith (sep : String) : List String → String
  | [] => ""
  | [x] => x
  | x :: xs => x ++ sep ++ joinWith sep xs

def renderCaptures (names : List String) (vals : List (Option (List Char))) : String :=
  joinWith "|" ((names.zip vals).filterMap fun pair =>
    match pair.2 with
    | some seg => some s!"{pair.1}={String.ofList seg}"
    | none => none)

theorem matches?_tokensMatch {p : Pattern} {path : List Char}
    {out : List (Option (List Char))} (h : p.matches? path = some out) :
    TokensMatch p.tokens path :=
  (matchAux_sound p.tokens path (List.replicate p.names.length none) out h).1

theorem matches?_captures_length {p : Pattern} {path : List Char}
    {out : List (Option (List Char))} (h : p.matches? path = some out) :
    out.length = p.names.length := by
  have hlen := (matchAux_sound p.tokens path (List.replicate p.names.length none) out h).2.1
  simpa using hlen

theorem matches?_captures_ok {p : Pattern} {path : List Char}
    {out : List (Option (List Char))} (h : p.matches? path = some out) :
    CapturesOK out := by
  have hOK : CapturesOK (List.replicate p.names.length none) := by
    intro i seg hget
    rw [List.getElem?_replicate] at hget
    split at hget
    · simp at hget
    · simp at hget
  exact (matchAux_sound p.tokens path (List.replicate p.names.length none) out h).2.2 hOK

theorem matches?_isSome_iff (p : Pattern) (path : List Char) :
    (∃ out, p.matches? path = some out) ↔ TokensMatch p.tokens path := by
  constructor
  · rintro ⟨out, hout⟩
    exact matches?_tokensMatch hout
  · intro hm
    exact matchAux_complete p.tokens path (List.replicate p.names.length none) hm

def checkVectors : IO Unit := do
  let content ← IO.FS.readFile "glob-vectors.csv"
  let mut checked := 0
  let mut failures := 0
  for line in content.splitOn "\n" do
    let line := line.trimAscii.toString
    if line.isEmpty then continue
    match line.splitOn "," with
    | [kind, pattern, path, matched, captures] =>
      checked := checked + 1
      let p? := compilePattern pattern.toList
      if kind == "match" then
        match p? with
        | none =>
          failures := failures + 1
          IO.println s!"unexpected compile failure: {pattern}"
        | some p =>
          match matchAux p.tokens path.toList (List.replicate p.names.length none) with
          | none =>
            if matched != "0" || captures != "" then
              failures := failures + 1
              IO.println s!"match mismatch {pattern} {path}: model none, code {matched} {captures}"
          | some vals =>
            let gotMatched := "1"
            let gotCaptures := renderCaptures p.names vals
            if matched != gotMatched || captures != gotCaptures then
              failures := failures + 1
              IO.println s!"match mismatch {pattern} {path}: model {gotMatched} {gotCaptures}, code {matched} {captures}"
      else if kind == "reject" then
        match p? with
        | some _ =>
          failures := failures + 1
          IO.println s!"expected reject but model compiled: {pattern}"
        | none => pure ()
      else
        failures := failures + 1
        IO.println s!"unknown kind: {kind}"
    | _ =>
      failures := failures + 1
      IO.println s!"unparsable line: {line}"
  if failures == 0 then
    IO.println s!"{checked} glob vectors agree with the model"
  else
    IO.eprintln s!"{failures} of {checked} glob vectors disagree with the model"
    IO.Process.exit 1

end Kaseifu

def main : IO Unit := Kaseifu.checkVectors
