# Asking Stan

`ask` is a talk with Stan, an old TV repairman who lives in Flyback and knows its manual by heart, more or less. His words come from a language model on a computer of yours at home. Without one everything else works as before, and nothing of this is seen.

```
/ ask how full is my card?
We had 170 kilobytes on a disk and said thank you. This shows what is used and what is left.
  df
If it gets tight, throw out old states, not me.
/ df
```

## What it needs

A computer in your network with a language model that speaks OpenAI's interface (`/v1/chat/completions`), as llama.cpp, Ollama, vLLM and LM Studio do. He tells it a lot about Flyback before your question, so it wants room for 16,000 tokens at least, and a model with about 30 billion parameters knows much better what it talks about than a small one.
Ollama has less room than that unless it is told (`OLLAMA_CONTEXT_LENGTH=16384`), and like many others it listens only to its own computer at first (`OLLAMA_HOST=0.0.0.0`).

## Setting it up

`ask setup` asks for the address, the key and the model. In the menu *Flyback*, *Ask Stan* does the same. One by one:

| | |
|---|---|
| `ask setup address 192.168.1.20:8000` | where the model is; `http://` and `/v1` can be left out |
| `ask setup key` | asks for the key, if the server wants one. What you type or paste isn't shown |
| `ask setup model` | the models that are there, to choose one; `ask setup model NAME` takes this one |
| `ask -l` | only lists them |

A key is long, so paste it. From a PC that [is paired](shell.md#network):

```
ssh ADDRESS             # then: ask setup key, paste, Enter
ssh ADDRESS 'ask setup key' < key.txt
```

As a word of the line (`ask setup key abc`) it isn't taken, because it would stand in the history of both computers.

## Talking

| | |
|---|---|
| `ask how do I copy a disk?` | one answer |
| `ask` | a talk, until Escape |
| `ask why` | what went wrong: he gets the last command and what it said. After an error a small line reminds you of it |
| `ask new` | he forgets what was said |
| `ask off`, `ask on` | he goes home, and comes back |

Escape or Ctrl+C stops an answer. He answers in the language of the question.

The commands that he names come into the line when he is done, one after the other: Enter runs one, Escape takes them away. He runs nothing himself. Flyback looks at each before you see it: whether there is such a command, with these options, and the folders it names. If not, he has to think again.
That doesn't make it right. Read before you press Enter; where something is lost for good Flyback asks, as always.

## What goes where

- The computer with the model gets your question, the talk, what he looked up, the version of Flyback, the folder you are in, the names of sticks, shares, apps and settings and the game in front; with `ask why` also the last command and what it said. Files only if their text was printed by that command.
- Only a computer at home is asked. Key and talk go there over plain http, which anybody in between can read; that is why an address out there is refused.
- Address and key are in `/system/stan` on the card. Neither the shell nor SFTP shows that file, and the program that talks with the model doesn't get to see them either. Whoever has the card can read it. Another address forgets the key.
- The talk is in `/home/.stan`, the last 12 questions of it. `ask new` empties it.
- What a model says are words to Flyback, and nothing else: control characters are taken out, an answer has an end, and nothing in it starts anything.

He is a language model in an old work coat: he can be wrong, in good sentences.
