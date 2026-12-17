# ADR 0004: plano editável executado por cursor durável

## Estado

Aceito na implementação inicial da F17, com interface editável inicial e ações de escrita ainda pendentes.

## Contexto

O modelo pode propor passos, mas não pode decidir autorização nem executar ferramentas. Persistir somente uma proposta curta impediria revisão humana, retomada e auditoria. Executar o plano inteiro dentro de uma chamada de inferência manteria consumo ocioso durante esperas e dificultaria recuperação após queda.

## Decisão

- Persistir o plano estruturado validado na invocação, separado de prompt/raciocínio bruto.
- Criar rascunho editável com revisões imutáveis, extração determinística e perguntas de ambiguidade.
- Ativar somente por ação explícita, com limites de duração/repetição e cursor persistente que nomeia a ação do próximo passo.
- Enfileirar um passo por vez. O worker não chama modelo para executar passos; esperas não consomem inferência.
- Permitir inicialmente somente `project.read`. `observe`, `validate`, `verify` e `act` podem executar essa ferramenta exclusivamente como leitura para exercitar o ciclo completo; qualquer ação fora dessa fronteira bloqueia e pausa, em vez de improvisar efeito.
- Revalidar revisão do plano e versão do objetivo antes do efeito. Mudança expira a autorização.
- Usar o contador de reivindicações da fila como limite duro de repetição sem progresso persistido. Ao exceder o teto, bloquear antes de qualquer leitura/ação.
- Capturar a revisão do registry na ativação, recusar ferramenta indisponível e bloquear o efeito se a revisão mudar. Registrar auditoria em cada tentativa de `project.read` e também ao negar uma ferramenta fora da fronteira somente leitura antes do efeito.
- Interromper um plano ativo somente com motivo, pausando-o e cancelando trabalhos pendentes na mesma transação. Um efeito já confirmado não é desfeito; trabalho adicional é impedido. Trabalho atrasado em plano inativo é descartado sem erro de passo.
- Retomar somente interrupção manual válida, revalidando objetivo e ferramenta. Quando o job anterior terminou sem efeito, criar um novo job durável ligado ao anterior em vez de reabrir um estado terminal. Cancelamento é terminal e também cancela trabalhos pendentes.

## Alternativas consideradas

1. **Executar o plano inteiro na microVM de inferência.** Menos transições, mas manteria VM/modelo ativos durante espera e misturaria proposta com autorização. Rejeitada.
2. **Salvar apenas texto livre.** Mais simples, mas não seria editável/validável nem permitiria cursor seguro. Rejeitada.
3. **Permitir ações genéricas desde o início.** Aceleraria demonstração, mas contornaria políticas e prova. Rejeitada; ações ficam bloqueadas até F19/F25 integrarem permissões.
4. **Reprocessar automaticamente espera por timer.** Criaria repetição sem necessidade. A retomada inicial é explícita; eventos nomeados serão ligados depois.

## Consequências e retorno

O ciclo fica auditável, recuperável, interrompível e exercitável de ponta a ponta em modo somente leitura, mas ainda não é o agente completo: perguntas interativas, eventos automáticos, ciclos realmente dinâmicos e ações de escrita autorizadas precisam evoluir. As migrações são aditivas. Planos já ativos antes da captura de revisões ficam com mapa vazio e falham fechados; a retomada exige novo rascunho/ativação autorizada, não preenchimento retroativo silencioso. Antes de uso real, reversão é remover rotas/worker e não aplicar as migrações. Depois de dados reais, não apagar planos; desligue workers, conclua ou pause planos ativos e preserve revisões para auditoria.
