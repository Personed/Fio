# ADR 0004: plano editável executado por cursor durável

## Estado

Aceito na implementação inicial da F17, com interface editável inicial e ações de escrita ainda pendentes.

## Contexto

O modelo pode propor passos, mas não pode decidir autorização nem executar ferramentas. Persistir somente uma proposta curta impediria revisão humana, retomada e auditoria. Executar o plano inteiro dentro de uma chamada de inferência manteria consumo ocioso durante esperas e dificultaria recuperação após queda.

## Decisão

- Persistir o plano estruturado validado na invocação, separado de prompt/raciocínio bruto.
- Criar rascunho editável com revisões imutáveis, extração determinística e perguntas de ambiguidade.
- Ativar somente por ação explícita, com limites de duração/repetição e cursor persistente.
- Enfileirar um passo por vez. O worker não chama modelo para executar passos; esperas não consomem inferência.
- Permitir inicialmente somente `project.read`. Qualquer ação fora da fronteira bloqueia e pausa, em vez de improvisar efeito.
- Revalidar revisão do plano e versão do objetivo antes do efeito. Mudança expira a autorização.
- Usar o contador de reivindicações da fila como limite duro de repetição sem progresso persistido. Ao exceder o teto, bloquear antes de qualquer leitura/ação.
- Revalidar `project.read` no registry e registrar auditoria em cada tentativa de efeito. A comparação com a revisão do registry vigente na ativação ainda será adicionada.

## Alternativas consideradas

1. **Executar o plano inteiro na microVM de inferência.** Menos transições, mas manteria VM/modelo ativos durante espera e misturaria proposta com autorização. Rejeitada.
2. **Salvar apenas texto livre.** Mais simples, mas não seria editável/validável nem permitiria cursor seguro. Rejeitada.
3. **Permitir ações genéricas desde o início.** Aceleraria demonstração, mas contornaria políticas e prova. Rejeitada; ações ficam bloqueadas até F19/F25 integrarem permissões.
4. **Reprocessar automaticamente espera por timer.** Criaria repetição sem necessidade. A retomada inicial é explícita; eventos nomeados serão ligados depois.

## Consequências e retorno

O ciclo fica auditável e recuperável, mas ainda não é o agente completo: perguntas interativas, eventos automáticos, ciclos dinâmicos e ações autorizadas precisam evoluir. A migração é aditiva. Antes de uso real, reversão é remover rotas/worker e não aplicar a migração. Depois de dados reais, não apagar planos; desligue workers, conclua ou pause planos ativos e preserve revisões para auditoria.
