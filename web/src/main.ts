import { mount } from 'svelte';
import Root from './Root.svelte';
import './lib/styles/tokens.css';
import './lib/styles/base.css';

const target = document.getElementById('app');
if (!target) throw new Error('Missing #app mount point');

export default mount(Root, { target });
