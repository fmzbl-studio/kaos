if exists("b:current_syntax")
  finish
endif

syntax match rebisAtom /[^][(){}<>";`[:space:]]\+/
syntax match rebisOperator /\[\]\|<\/>\|<->\|>-<\|->\|<-\|<>\|><\|?\~\|?#\|%?\|`\|\^/
syntax region rebisGroup transparent matchgroup=rebisParen start=/(/ end=/)/ contains=rebisAtom,rebisOperator,rebisPrompt,rebisComment,rebisGroup,rebisContext
syntax match rebisParen /[][]\|[{}]/

" Angles delimit context only after ?<; quoted/commented angles remain data.
" Parenthesized selectors protect their own ordinary arrow punctuation.
syntax region rebisContext transparent matchgroup=rebisOperator start=/?</ end=/>/ contains=rebisAtom,rebisPrompt,rebisComment,rebisGroup,rebisContextBranch
syntax region rebisContextBranch contained transparent matchgroup=rebisOperator start=/</ end=/>/ contains=rebisAtom,rebisPrompt,rebisComment,rebisGroup,rebisContextBranch
syntax region rebisPrompt start=/"/ skip=/\\./ end=/"/
syntax match rebisComment /;.*/

highlight default link rebisOperator Operator
highlight default link rebisAtom Identifier
highlight default link rebisParen Delimiter
highlight default link rebisPrompt String
highlight default link rebisComment Comment

let b:current_syntax = "rebis"
