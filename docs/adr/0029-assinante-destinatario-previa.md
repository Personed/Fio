# ADR 0029 · Assinante pagador e destinatário de prévia

Data: 2026-12-18
Estado: aceito em modo de teste

## Contexto

O mesmo produto trata de dois papéis comerciais diferentes: o responsável/dono do espaço que contrata e paga a assinatura e o destinatário externo do cliente que apenas avalia uma prévia autorizada. Se esses papéis forem confundidos, o produto pode exigir conta ou pagamento do cliente final, conceder acesso interno indevido ou interpretar aceite externo como autorização comercial.

O banco já separa `billing_customers`, `auth_sessions`, `recipients` e `preview_sessions`; a autenticação já rejeita token de prévia como sessão do painel. Faltava tornar essa fronteira visível na API e na contratação, em vez de deixá-la apenas implícita no esquema.

## Decisão

1. O pagador da assinatura é o dono do espaço. `billing_customers` continua exigindo dono/CSRF no servidor, o checkout e a abertura do portal revalidam que o cliente de cobrança pertence ao dono atual antes de criar intenção/capability e a resposta comercial informa essa propriedade.
2. O destinatário de prévia é um contato externo do cliente. Ele não é membro do espaço, não precisa de assinatura, não recebe permissão do painel e não vira pagador por avaliar uma entrega.
3. A credencial de prévia é independente da sessão autenticada do painel. Token de prévia não é aceito como sessão de trabalho e as credenciais não compartilham a sessão do painel; quando o portal existir, sessão do painel não poderá ser aceita como prova de posse do canal externo.
4. `/v1/account/plan` expõe `commercial_roles` versionado e a Conta mostra essa separação antes do checkout. Se o contrato de papéis estiver ausente ou inconsistente, a interface bloqueia checkout e abertura de portal em vez de presumir a fronteira; revogação defensiva permanece disponível.
5. Esta fatia não implementa o portal completo de prévia, convite por desafio, aceite/reabertura ou envio externo; esses escopos permanecem em F57–F63. Também não implementa provedor de pagamento externo real.

## Alternativas consideradas

- **Exigir conta ou assinatura do cliente final:** rejeitado porque contradiz o requisito do produto e criaria cobrança/acesso indevidos.
- **Inferir o destinatário por e-mail, telefone ou URL:** rejeitado porque identidade externa exige credencial independente e vínculo de entrega/contato.
- **Esconder a distinção no banco sem expor na interface:** rejeitado porque o responsável precisa entender quem paga antes de contratar.
- **Implementar o portal completo nesta fatia:** adiado porque o portal exige projeção versionada, desafio de posse, mídia autorizada, aceite e revogação previstos em F57–F59.

## Consequências

A contratação deixa explícito que a assinatura pertence ao espaço do responsável e que, quando uma prévia for autorizada, o cliente final não precisará assinar o Fio para avaliá-la. A API passa a ter uma representação verificável dessa separação, com prova estrutural de que destinatário/prévia não possuem vínculo de usuário, sessão do painel ou assinatura.

A implementação não fecha F31 nem F57–F59: falta o portal completo da prévia, o desafio de verificação, o aceite/reabertura, o provedor externo real e a conciliação financeira.

## Reversão

Remover `commercial_roles` da resposta, a revalidação de pagador e o texto da Conta. Não há migração, cobrança ou efeito externo a desfazer.
