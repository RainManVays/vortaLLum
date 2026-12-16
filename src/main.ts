import { mount } from 'svelte'
import '../seed/theme.css'
import './app.css'
import App from './App.svelte'

mount(App, { target: document.getElementById('app')! })
