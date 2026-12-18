# Evidência sanitizada de F26

Dados sintéticos. As imagens finais correspondem ao reteste após correção das duas falhas visuais encontradas no navegador real.

- `visualizacao-desktop.webp`: manifestos passed/failed, metadados por revisão, objetos e estados legíveis em desktop.
- `visualizacao-mobile-360.webp`: mesma visualização em 360 px sem rolagem horizontal interna.
- `conteudo-autorizado-sanitizado.webp`: objeto autorizado servido com remoções visíveis de email, telefone e segredo.
- `reteste-navegador-animado.webp`: animação curta do reteste final em navegador real, com desktop, 360 px e abertura autorizada do objeto sanitizado.
- `metricas-desktop.json` e `metricas-mobile.json`: medidas objetivas do reteste.
- `teste-backend.txt`: saída do teste backend PostgreSQL na execução local.

O vídeo bruto do navegador e artefatos temporários não são commitados. As capturas não contêm credenciais nem dados pessoais reais.
