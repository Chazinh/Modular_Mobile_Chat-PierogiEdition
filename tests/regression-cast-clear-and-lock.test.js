import test from 'node:test';
import assert from 'node:assert/strict';
import { tempStore, newConv, turn } from './helpers.js';
import { CURATED_MODELS } from '../client/src/huggingface.js';

const baseExt = (over = {}) => ({
  summary: 'Turno processado.',
  cast: [],
  scene: null,
  facts: [],
  relationships: [],
  openThreads: [],
  resolvedThreads: [],
  ...over,
});

test('clearHistory limpa elenco narrativo para nova conversa e impede acúmulo infinito', async () => {
  const t = await tempStore();
  try {
    const c = await newConv(t.store, {
      prompt: 'Personagens:\nMira Solano: Maga principal.',
    });
    await t.store.call('upsertCast', c.id, [
      { name: 'Mira Solano', description: 'Maga principal.', source: 'card' },
      { name: 'Guardião', description: 'Personagem manual', source: 'manual', confirmed: true },
    ]);

    const t1 = await turn(t.store, c.id, 'Dona Marta abre a porta.', 'Dona Marta: Olá!');
    await t.store.call('applyExtraction', {
      convId: c.id,
      interactionId: t1.interactionId,
      versionId: t1.versionId,
      versionIds: [t1.versionId],
      sourceText: 'Dona Marta abre a porta.',
      extraction: baseExt({
        cast: [{ name: 'Dona Marta', description: 'Mãe de Alex' }],
      }),
    });
    let names = (await t.store.call('listCast', c.id)).map((x) => x.name);
    assert.ok(names.includes('Dona Marta'));

    await t.store.call('clearHistory', c.id);
    names = (await t.store.call('listCast', c.id)).map((x) => x.name);
    assert.equal(names.includes('Dona Marta'), false, 'NPC narrativo antigo deve sumir ao apagar histórico');
    assert.ok(names.includes('Mira Solano'), 'personagem da ficha .txt deve permanecer');
    assert.ok(names.includes('Guardião'), 'personagem manual deve permanecer');
    assert.ok(names.includes('Alex'), 'persona do usuário deve permanecer');
  } finally {
    await t.cleanup();
  }
});

test('descrição e parentesco de personagem narrativo permanecem travados nos turnos seguintes', async () => {
  const t = await tempStore();
  try {
    const c = await newConv(t.store);
    const t1 = await turn(t.store, c.id, 'Clara, mãe de Alex, chega em casa.', 'Clara: Cheguei!');
    await t.store.call('applyExtraction', {
      convId: c.id,
      interactionId: t1.interactionId,
      versionId: t1.versionId,
      versionIds: [t1.versionId],
      sourceText: 'Clara, mãe de Alex, chega em casa. Clara: Cheguei!',
      extraction: baseExt({
        cast: [{ name: 'Clara', description: 'Mãe de Alex, calma e protetora' }],
        relationships: [{ a: 'Clara', b: 'Alex', description: 'mãe de Alex' }],
      }),
    });

    const t2 = await turn(t.store, c.id, 'Clara conversa com Lia e Bruno na varanda.', 'Clara: Oi pessoal.');
    await t.store.call('applyExtraction', {
      convId: c.id,
      interactionId: t2.interactionId,
      versionId: t2.versionId,
      versionIds: [t2.versionId],
      sourceText: 'Clara conversa com Lia e Bruno na varanda. Clara: Oi pessoal.',
      extraction: baseExt({
        cast: [{ name: 'Clara', aliases: ['Dona Clara'], description: 'Irmão de Bruno' }],
        relationships: [
          { a: 'Clara', b: 'Alex', description: 'Conversaram sobre planos' },
          { a: 'Clara', b: 'Lia', description: 'mãe de Lia' },
          { a: 'Clara', b: 'Bruno', description: 'irmão de Bruno' },
        ],
      }),
    });

    const cast = await t.store.call('listCast', c.id);
    const clara = cast.find((x) => x.name === 'Clara');
    assert.equal(clara.description, 'Mãe de Alex, calma e protetora');
    assert.ok(clara.aliases.includes('Dona Clara'));

    const mem = await t.store.call('memoryOverview', c.id);
    const relAlex = mem.relationships.find((r) => r.a === 'Clara' && r.b === 'Alex');
    assert.ok(relAlex && relAlex.description.toLowerCase().includes('mãe de alex'));
    assert.equal(mem.relationships.some((r) => r.a === 'Clara' && r.b === 'Lia'), false);
    assert.equal(mem.relationships.some((r) => r.a === 'Clara' && r.b === 'Bruno'), false);
  } finally {
    await t.cleanup();
  }
});

test('CURATED_MODELS expõe Qwen 3.5 4B Q6_K para PC 6 GB VRAM preservando modelo oficial mobile', () => {
  const qwenPc = CURATED_MODELS.find((m) => m.id === 'qwen-3.5-4b-q6k-pc');
  assert.ok(qwenPc, 'Qwen 3.5 4B Q6_K deve estar listado em CURATED_MODELS');
  assert.equal(qwenPc.repo, 'unsloth/Qwen3.5-4B-GGUF');
  assert.equal(qwenPc.filename, 'Qwen3.5-4B-Q6_K.gguf');
  assert.equal(Boolean(qwenPc.isOfficialChat), false, 'não pode substituir o pin oficial mobile');
});
