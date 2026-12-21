import { mount } from 'svelte';
import App from './App.svelte';
import '../../docs/design/tokens.css';
import './style.css';
mount(App, { target: document.getElementById('app')! });

